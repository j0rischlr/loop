//! Lecture progressive : le téléchargement, le décodage Symphonia et la
//! sortie rodio tournent hors du fil de l'interface.
//!
//! Le décodeur consomme les octets au fil de l'eau. La lecture démarre dès
//! que les premiers échantillons sont prêts, sans attendre la fin du fichier.
//! Le fichier n'est pas annoncé comme adressable (`is_seekable = false`) pour
//! éviter qu'un démultiplexeur ne lise la fin avant le premier son (cas
//! fréquent du MP3). La barre de lecture se déplace dans les échantillons
//! déjà décodés : un saut au-delà de cette zone attend la suite du décodage.

use std::io::{self, Read, Seek, SeekFrom};
use std::num::{NonZeroU16, NonZeroU32};
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, Ordering};
use std::sync::{Arc, Condvar, Mutex};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

use symphonia::core::audio::SampleBuffer;
use symphonia::core::codecs::{DecoderOptions, CODEC_TYPE_NULL};
use symphonia::core::errors::Error as SymError;
use symphonia::core::formats::FormatOptions;
use symphonia::core::io::{MediaSource, MediaSourceStream};
use symphonia::core::meta::MetadataOptions;
use symphonia::core::probe::Hint;

use rodio::Source;

use crate::eq::{EqProcessor, EqShared, SpectrumAnalyzer, BAND_COUNT};

const NONE_MS: u64 = u64::MAX;

#[derive(Clone)]
pub struct ByteStream {
    inner: Arc<Mutex<ByteInner>>,
    cv: Arc<Condvar>,
    cancel: Arc<AtomicBool>,
}

struct ByteInner {
    data: Vec<u8>,
    finished: bool,
    error: Option<String>,
}

pub struct ByteReader {
    inner: Arc<Mutex<ByteInner>>,
    cv: Arc<Condvar>,
    cancel: Arc<AtomicBool>,
    pos: u64,
}

impl ByteStream {
    pub fn new(cancel: Arc<AtomicBool>) -> Self {
        Self {
            inner: Arc::new(Mutex::new(ByteInner {
                data: Vec::new(),
                finished: false,
                error: None,
            })),
            cv: Arc::new(Condvar::new()),
            cancel,
        }
    }

    pub fn reader(&self) -> ByteReader {
        ByteReader {
            inner: self.inner.clone(),
            cv: self.cv.clone(),
            cancel: self.cancel.clone(),
            pos: 0,
        }
    }

    pub fn append(&self, chunk: &[u8]) {
        if chunk.is_empty() {
            return;
        }
        let mut guard = self.inner.lock().expect("tampon");
        guard.data.extend_from_slice(chunk);
        self.cv.notify_all();
    }

    pub fn finish(&self) {
        let mut guard = self.inner.lock().expect("tampon");
        guard.finished = true;
        self.cv.notify_all();
    }

    pub fn fail(&self, message: impl Into<String>) {
        let mut guard = self.inner.lock().expect("tampon");
        guard.error = Some(message.into());
        guard.finished = true;
        self.cv.notify_all();
    }

    pub fn kick(&self) {
        self.cv.notify_all();
    }
}

impl Read for ByteReader {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        if buf.is_empty() {
            return Ok(0);
        }
        let mut guard = self.inner.lock().expect("tampon");
        loop {
            if self.cancel.load(Ordering::Relaxed) {
                return Err(io::Error::new(
                    io::ErrorKind::Interrupted,
                    "lecture annulée",
                ));
            }
            if (self.pos as usize) < guard.data.len() {
                let start = self.pos as usize;
                let count = (guard.data.len() - start).min(buf.len());
                buf[..count].copy_from_slice(&guard.data[start..start + count]);
                self.pos += count as u64;
                return Ok(count);
            }
            if let Some(message) = &guard.error {
                return Err(io::Error::other(message.clone()));
            }
            if guard.finished {
                return Ok(0);
            }
            guard = self.cv.wait(guard).expect("tampon");
        }
    }
}

impl Seek for ByteReader {
    fn seek(&mut self, pos: SeekFrom) -> io::Result<u64> {
        let target = match pos {
            SeekFrom::Start(value) => value,
            SeekFrom::Current(delta) => {
                if delta >= 0 {
                    self.pos.saturating_add(delta as u64)
                } else {
                    self.pos.saturating_sub(delta.unsigned_abs())
                }
            }
            SeekFrom::End(_) => {
                return Err(io::Error::new(
                    io::ErrorKind::Unsupported,
                    "positionnement depuis la fin indisponible en lecture progressive",
                ));
            }
        };
        let mut guard = self.inner.lock().expect("tampon");
        loop {
            if self.cancel.load(Ordering::Relaxed) {
                return Err(io::Error::new(
                    io::ErrorKind::Interrupted,
                    "lecture annulée",
                ));
            }
            if target <= guard.data.len() as u64 {
                self.pos = target;
                return Ok(self.pos);
            }
            if guard.finished {
                return Err(io::Error::new(
                    io::ErrorKind::UnexpectedEof,
                    "position au-delà des données reçues",
                ));
            }
            guard = self.cv.wait(guard).expect("tampon");
        }
    }
}

impl MediaSource for ByteReader {
    fn is_seekable(&self) -> bool {
        false
    }

    fn byte_len(&self) -> Option<u64> {
        None
    }
}

#[derive(Clone)]
pub struct GrowingPcm {
    inner: Arc<Mutex<PcmInner>>,
    cv: Arc<Condvar>,
}

struct PcmInner {
    samples: Vec<f32>,
    channels: u16,
    rate: u32,
    ready: bool,
    finished: bool,
    error: Option<String>,
}

impl GrowingPcm {
    pub fn new() -> Self {
        Self {
            inner: Arc::new(Mutex::new(PcmInner {
                samples: Vec::new(),
                channels: 0,
                rate: 0,
                ready: false,
                finished: false,
                error: None,
            })),
            cv: Arc::new(Condvar::new()),
        }
    }

    pub fn set_format(&self, channels: u16, rate: u32) {
        let mut guard = self.inner.lock().expect("pcm");
        guard.channels = channels.max(1);
        guard.rate = rate.max(1);
        guard.ready = true;
        self.cv.notify_all();
    }

    pub fn push(&self, samples: &[f32]) {
        if samples.is_empty() {
            return;
        }
        let mut guard = self.inner.lock().expect("pcm");
        guard.samples.extend_from_slice(samples);
        self.cv.notify_all();
    }

    pub fn finish(&self) {
        let mut guard = self.inner.lock().expect("pcm");
        guard.finished = true;
        self.cv.notify_all();
    }

    pub fn fail(&self, message: impl Into<String>) {
        let mut guard = self.inner.lock().expect("pcm");
        guard.error = Some(message.into());
        guard.finished = true;
        self.cv.notify_all();
    }

    pub fn kick(&self) {
        self.cv.notify_all();
    }

    pub fn sample_count(&self) -> usize {
        self.inner.lock().expect("pcm").samples.len()
    }

    pub fn is_finished(&self) -> bool {
        self.inner.lock().expect("pcm").finished
    }

    pub fn wait_for_samples(&self, count: usize, timeout: Duration) -> bool {
        let deadline = Instant::now() + timeout;
        let mut guard = self.inner.lock().expect("pcm");
        loop {
            if guard.samples.len() >= count {
                return true;
            }
            if guard.finished {
                return guard.samples.len() >= count;
            }
            let now = Instant::now();
            if now >= deadline {
                return false;
            }
            let (next, _) = self.cv.wait_timeout(guard, deadline - now).expect("pcm");
            guard = next;
        }
    }

    fn wait_playable(&self, cancel: &AtomicBool, timeout: Duration) -> Result<(u16, u32), String> {
        let deadline = Instant::now() + timeout;
        let mut guard = self.inner.lock().expect("pcm");
        loop {
            if cancel.load(Ordering::Relaxed) {
                return Err("Lecture annulée.".into());
            }
            if let Some(message) = &guard.error {
                return Err(message.clone());
            }
            if guard.ready && !guard.samples.is_empty() {
                return Ok((guard.channels, guard.rate));
            }
            if guard.finished {
                return Err(guard
                    .error
                    .clone()
                    .unwrap_or_else(|| "Le fichier audio n'a pas pu être décodé.".into()));
            }
            let now = Instant::now();
            if now >= deadline {
                return Err("Délai dépassé pendant la mise en mémoire tampon.".into());
            }
            let (next, _) = self.cv.wait_timeout(guard, deadline - now).expect("pcm");
            guard = next;
        }
    }
}

impl Default for GrowingPcm {
    fn default() -> Self {
        Self::new()
    }
}

pub fn decode_stream(
    reader: ByteReader,
    pcm: GrowingPcm,
    suffix: &str,
    cancel: Arc<AtomicBool>,
) -> Result<(), String> {
    let source = MediaSourceStream::new(Box::new(reader), Default::default());
    let mut hint = Hint::new();
    if !suffix.is_empty() {
        hint.with_extension(suffix);
    }
    let probed = symphonia::default::get_probe()
        .format(
            &hint,
            source,
            &FormatOptions::default(),
            &MetadataOptions::default(),
        )
        .map_err(|_| "Format audio non reconnu.".to_string())?;
    let mut format = probed.format;
    let track = format
        .tracks()
        .iter()
        .find(|track| track.codec_params.codec != CODEC_TYPE_NULL)
        .ok_or_else(|| "Aucune piste audio dans le flux.".to_string())?;
    let track_id = track.id;
    let params = track.codec_params.clone();
    let mut decoder = symphonia::default::get_codecs()
        .make(&params, &DecoderOptions::default())
        .map_err(|_| "Décodeur audio indisponible pour ce format.".to_string())?;
    let mut sample_buf: Option<SampleBuffer<f32>> = None;
    let mut announced = false;

    loop {
        if cancel.load(Ordering::Relaxed) {
            return Ok(());
        }
        let packet = match format.next_packet() {
            Ok(packet) => packet,
            Err(SymError::ResetRequired) => {
                decoder.reset();
                continue;
            }
            Err(SymError::IoError(err))
                if err.kind() == io::ErrorKind::UnexpectedEof
                    || err.kind() == io::ErrorKind::Interrupted =>
            {
                break;
            }
            Err(_) => break,
        };
        if packet.track_id() != track_id {
            continue;
        }
        let decoded = match decoder.decode(&packet) {
            Ok(decoded) => decoded,
            Err(SymError::DecodeError(_)) => continue,
            Err(SymError::ResetRequired) => {
                decoder.reset();
                continue;
            }
            Err(SymError::IoError(err)) if err.kind() == io::ErrorKind::Interrupted => {
                return Ok(())
            }
            Err(_) => break,
        };
        let spec = *decoded.spec();
        if !announced {
            let channels = u16::try_from(spec.channels.count()).unwrap_or(1).max(1);
            pcm.set_format(channels, spec.rate.max(1));
            announced = true;
        }
        let buffer = sample_buf
            .get_or_insert_with(|| SampleBuffer::<f32>::new(decoded.capacity() as u64, spec));
        buffer.copy_interleaved_ref(decoded);
        pcm.push(buffer.samples());
    }
    pcm.finish();
    Ok(())
}

#[derive(Clone)]
pub struct Shared {
    display_ms: Arc<AtomicU64>,
    duration_ms: Arc<AtomicU64>,
    rate: Arc<AtomicU32>,
    channels: Arc<AtomicU32>,
    playing: Arc<AtomicBool>,
    buffering: Arc<AtomicBool>,
    generation: Arc<AtomicU64>,
    finished_gen: Arc<AtomicU64>,
    seek_ms: Arc<AtomicU64>,
    seek_nonce: Arc<AtomicU64>,
    energy_bits: Arc<AtomicU32>,
    pulse_bits: Arc<AtomicU32>,
    eq: Arc<EqShared>,
    error: Arc<Mutex<Option<String>>>,
}

impl Shared {
    fn new() -> Self {
        Self {
            display_ms: Arc::new(AtomicU64::new(0)),
            duration_ms: Arc::new(AtomicU64::new(0)),
            rate: Arc::new(AtomicU32::new(0)),
            channels: Arc::new(AtomicU32::new(0)),
            playing: Arc::new(AtomicBool::new(false)),
            buffering: Arc::new(AtomicBool::new(false)),
            generation: Arc::new(AtomicU64::new(0)),
            finished_gen: Arc::new(AtomicU64::new(0)),
            seek_ms: Arc::new(AtomicU64::new(NONE_MS)),
            seek_nonce: Arc::new(AtomicU64::new(0)),
            energy_bits: Arc::new(AtomicU32::new(0.0f32.to_bits())),
            pulse_bits: Arc::new(AtomicU32::new(0.0f32.to_bits())),
            eq: Arc::new(EqShared::new()),
            error: Arc::new(Mutex::new(None)),
        }
    }

    pub fn set_eq_enabled(&self, enabled: bool) {
        self.eq.set_enabled(enabled);
    }

    pub fn set_eq_bands(&self, gains: [f32; BAND_COUNT]) {
        self.eq.set_gains(gains);
    }

    pub fn set_eq_band(&self, index: usize, gain_db: f32) {
        self.eq.set_band(index, gain_db);
    }

    pub fn snapshot(&self) -> Snapshot {
        let generation = self.generation.load(Ordering::Relaxed);
        let finished_gen = self.finished_gen.load(Ordering::Relaxed);
        let playing = self.playing.load(Ordering::Relaxed);
        let (energy, beat_pulse, eq_spectrum, eq_peaks) = if playing {
            let (spec, peaks) = self.eq.read_spectrum();
            (
                f32::from_bits(self.energy_bits.load(Ordering::Relaxed)),
                f32::from_bits(self.pulse_bits.load(Ordering::Relaxed)),
                spec,
                peaks,
            )
        } else {
            (0.0, 0.0, [0.0; BAND_COUNT], [0.0; BAND_COUNT])
        };
        Snapshot {
            position_secs: self.display_ms.load(Ordering::Relaxed) as f64 / 1000.0,
            duration_secs: self.duration_ms.load(Ordering::Relaxed) as f64 / 1000.0,
            playing,
            buffering: self.buffering.load(Ordering::Relaxed),
            finished: generation != 0 && finished_gen == generation,
            generation,
            energy,
            beat_pulse,
            eq_spectrum,
            eq_peaks,
        }
    }

    pub fn take_error(&self) -> Option<String> {
        self.error.lock().ok().and_then(|mut guard| guard.take())
    }

    fn set_error(&self, message: impl Into<String>) {
        if let Ok(mut guard) = self.error.lock() {
            *guard = Some(message.into());
        }
    }
}

#[derive(Debug, Clone, Copy)]
pub struct Snapshot {
    pub position_secs: f64,
    pub duration_secs: f64,
    pub playing: bool,
    pub buffering: bool,
    pub finished: bool,
    pub generation: u64,
    pub energy: f32,
    pub beat_pulse: f32,
    pub eq_spectrum: [f32; BAND_COUNT],
    pub eq_peaks: [f32; BAND_COUNT],
}

enum Command {
    Play {
        url: String,
        suffix: String,
        duration: Duration,
        volume: f32,
        insecure_tls: bool,
    },
    Pause,
    Resume,
    Stop,
    Seek(Duration),
    Volume(f32),
}

pub struct Player {
    commands: std::sync::mpsc::Sender<Command>,
    shared: Shared,
    _thread: JoinHandle<()>,
}

impl Player {
    pub fn spawn() -> Self {
        let (tx, rx) = std::sync::mpsc::channel();
        let shared = Shared::new();
        let thread_state = shared.clone();
        let thread = thread::spawn(move || audio_thread(rx, thread_state));
        Self {
            commands: tx,
            shared,
            _thread: thread,
        }
    }

    pub fn shared(&self) -> Shared {
        self.shared.clone()
    }

    pub fn play_stream(
        &self,
        url: String,
        suffix: String,
        duration: Duration,
        volume: f32,
        insecure_tls: bool,
    ) {
        let _ = self.commands.send(Command::Play {
            url,
            suffix,
            duration,
            volume,
            insecure_tls,
        });
    }

    pub fn pause(&self) {
        let _ = self.commands.send(Command::Pause);
    }

    pub fn resume(&self) {
        let _ = self.commands.send(Command::Resume);
    }

    pub fn stop(&self) {
        let _ = self.commands.send(Command::Stop);
    }

    pub fn seek(&self, position: Duration) {
        let _ = self.commands.send(Command::Seek(position));
    }

    pub fn set_volume(&self, volume: f32) {
        let _ = self.commands.send(Command::Volume(volume.clamp(0.0, 1.0)));
    }
}

struct Inflight {
    cancel: Arc<AtomicBool>,
    bytes: ByteStream,
    pcm: GrowingPcm,
}

impl Inflight {
    fn cancel(&self) {
        self.cancel.store(true, Ordering::SeqCst);
        self.bytes.kick();
        self.pcm.kick();
    }
}

struct Prepared {
    generation: u64,
    channels: u16,
    rate: u32,
    pcm: GrowingPcm,
    duration: Duration,
}

fn audio_thread(rx: std::sync::mpsc::Receiver<Command>, state: Shared) {
    let opened = rodio::DeviceSinkBuilder::open_default_sink();
    let (sink, player) = match opened {
        Ok(mut sink) => {
            sink.log_on_drop(false);
            let player = rodio::Player::connect_new(sink.mixer());
            (Some(sink), Some(player))
        }
        Err(_) => {
            state.set_error(
                "Sortie audio indisponible. La bibliothèque reste consultable, mais pas la lecture.",
            );
            (None, None)
        }
    };
    let _keep_sink = sink;
    let (ready_tx, ready_rx) = std::sync::mpsc::channel::<Prepared>();
    let mut volume = 0.85f32;
    let mut inflight: Option<Inflight> = None;

    loop {
        match rx.recv_timeout(Duration::from_millis(40)) {
            Ok(command) => match command {
                Command::Play {
                    url,
                    suffix,
                    duration,
                    volume: next_volume,
                    insecure_tls,
                } => {
                    volume = next_volume;
                    if let Some(previous) = inflight.take() {
                        previous.cancel();
                    }
                    if let Some(player) = &player {
                        player.stop();
                    }
                    let generation = state.generation.fetch_add(1, Ordering::SeqCst) + 1;
                    state.finished_gen.store(0, Ordering::SeqCst);
                    state.display_ms.store(0, Ordering::SeqCst);
                    state.seek_ms.store(NONE_MS, Ordering::SeqCst);
                    state.seek_nonce.store(0, Ordering::SeqCst);
                    state
                        .duration_ms
                        .store(duration.as_millis() as u64, Ordering::SeqCst);
                    state.buffering.store(true, Ordering::SeqCst);
                    state.playing.store(false, Ordering::SeqCst);
                    if player.is_none() {
                        state.buffering.store(false, Ordering::SeqCst);
                        state.set_error("Aucune sortie audio n'est disponible.");
                        continue;
                    }
                    let cancel = Arc::new(AtomicBool::new(false));
                    let bytes = ByteStream::new(cancel.clone());
                    let pcm = GrowingPcm::new();
                    inflight = Some(Inflight {
                        cancel: cancel.clone(),
                        bytes: bytes.clone(),
                        pcm: pcm.clone(),
                    });
                    let download_bytes = bytes.clone();
                    let download_cancel = cancel.clone();
                    thread::spawn(move || {
                        download(url, insecure_tls, download_bytes, download_cancel)
                    });
                    let decode_pcm = pcm.clone();
                    let decode_reader = bytes.reader();
                    let decode_cancel = cancel;
                    thread::spawn(move || {
                        if let Err(message) =
                            decode_stream(decode_reader, decode_pcm.clone(), &suffix, decode_cancel)
                        {
                            decode_pcm.fail(message);
                        }
                    });
                    let wait_pcm = pcm;
                    let wait_cancel = inflight.as_ref().map(|item| item.cancel.clone()).unwrap();
                    let wait_state = state.clone();
                    let wait_tx = ready_tx.clone();
                    thread::spawn(move || {
                        match wait_pcm.wait_playable(&wait_cancel, Duration::from_secs(25)) {
                            Ok((channels, rate)) => {
                                if wait_cancel.load(Ordering::Relaxed)
                                    || wait_state.generation.load(Ordering::SeqCst) != generation
                                {
                                    return;
                                }
                                let _ = wait_tx.send(Prepared {
                                    generation,
                                    channels,
                                    rate,
                                    pcm: wait_pcm,
                                    duration,
                                });
                            }
                            Err(message) => {
                                if wait_state.generation.load(Ordering::SeqCst) == generation {
                                    wait_state.buffering.store(false, Ordering::SeqCst);
                                    wait_state.playing.store(false, Ordering::SeqCst);
                                    wait_state.set_error(message);
                                }
                            }
                        }
                    });
                }
                Command::Pause => {
                    if let Some(player) = &player {
                        player.pause();
                    }
                    state.playing.store(false, Ordering::SeqCst);
                }
                Command::Resume => {
                    if let Some(player) = &player {
                        player.play();
                    }
                    state.playing.store(true, Ordering::SeqCst);
                }
                Command::Stop => {
                    if let Some(previous) = inflight.take() {
                        previous.cancel();
                    }
                    if let Some(player) = &player {
                        player.stop();
                    }
                    state.playing.store(false, Ordering::SeqCst);
                    state.buffering.store(false, Ordering::SeqCst);
                }
                Command::Seek(position) => {
                    let duration_ms = state.duration_ms.load(Ordering::Relaxed);
                    let mut ms = position.as_millis() as u64;
                    if duration_ms > 0 {
                        ms = ms.min(duration_ms);
                    }
                    state.display_ms.store(ms, Ordering::SeqCst);
                    state.seek_ms.store(ms, Ordering::SeqCst);
                    state.seek_nonce.fetch_add(1, Ordering::SeqCst);
                }
                Command::Volume(value) => {
                    volume = value;
                    if let Some(player) = &player {
                        player.set_volume(value);
                    }
                }
            },
            Err(std::sync::mpsc::RecvTimeoutError::Timeout) => {}
            Err(std::sync::mpsc::RecvTimeoutError::Disconnected) => break,
        }

        while let Ok(prepared) = ready_rx.try_recv() {
            if state.generation.load(Ordering::SeqCst) != prepared.generation {
                continue;
            }
            let Some(player) = &player else { continue };
            state.rate.store(prepared.rate, Ordering::SeqCst);
            state
                .channels
                .store(u32::from(prepared.channels), Ordering::SeqCst);
            let source = PcmSource {
                pcm: prepared.pcm,
                channels: prepared.channels,
                rate: prepared.rate,
                duration: prepared.duration,
                state: state.clone(),
                generation: prepared.generation,
                cursor: 0,
                applied_seek: 0,
                lp_state: 0.0,
                bass_sq_sum: 0.0,
                rms_sq_sum: 0.0,
                block_count: 0,
                avg_bass: 0.02,
                smooth_energy: 0.0,
                smooth_pulse: 0.0,
                eq: EqProcessor::new(prepared.rate, prepared.channels),
                spectrum: SpectrumAnalyzer::new(prepared.rate),
                channel_index: 0,
                frame_sum: 0.0,
            };
            player.append(source);
            player.set_volume(volume);
            player.play();
            state.buffering.store(false, Ordering::SeqCst);
            state.playing.store(true, Ordering::SeqCst);
        }
    }
}

fn download(url: String, insecure_tls: bool, bytes: ByteStream, cancel: Arc<AtomicBool>) {
    if let Some(path) = url.strip_prefix("file://") {
        let mut file = match std::fs::File::open(path) {
            Ok(f) => f,
            Err(_) => {
                bytes.fail("Impossible d'ouvrir le fichier audio local.");
                return;
            }
        };
        let mut chunk = [0u8; 32 * 1024];
        loop {
            if cancel.load(Ordering::Relaxed) {
                bytes.finish();
                return;
            }
            match file.read(&mut chunk) {
                Ok(0) => {
                    bytes.finish();
                    return;
                }
                Ok(count) => bytes.append(&chunk[..count]),
                Err(_) => {
                    bytes.fail("Erreur de lecture du fichier audio local.");
                    return;
                }
            }
        }
    }
    let client = match reqwest::blocking::Client::builder()
        .connect_timeout(Duration::from_secs(10))
        .user_agent(concat!("loop/", env!("CARGO_PKG_VERSION")))
        .danger_accept_invalid_certs(insecure_tls)
        .build()
    {
        Ok(client) => client,
        Err(_) => {
            bytes.fail("Impossible de préparer le téléchargement.");
            return;
        }
    };
    let response = match client.get(&url).send() {
        Ok(response) => response,
        Err(_) => {
            bytes.fail("Impossible de télécharger le flux audio.");
            return;
        }
    };
    if !response.status().is_success() {
        bytes.fail("Le serveur a refusé le flux audio.");
        return;
    }
    let mut response = response;
    let mut chunk = [0u8; 16 * 1024];
    loop {
        if cancel.load(Ordering::Relaxed) {
            bytes.finish();
            return;
        }
        match response.read(&mut chunk) {
            Ok(0) => {
                bytes.finish();
                return;
            }
            Ok(count) => bytes.append(&chunk[..count]),
            Err(_) => {
                bytes.fail("Le flux audio a été interrompu.");
                return;
            }
        }
    }
}

struct PcmSource {
    pcm: GrowingPcm,
    channels: u16,
    rate: u32,
    duration: Duration,
    state: Shared,
    generation: u64,
    cursor: u64,
    applied_seek: u64,
    lp_state: f32,
    bass_sq_sum: f32,
    rms_sq_sum: f32,
    block_count: u32,
    avg_bass: f32,
    smooth_energy: f32,
    smooth_pulse: f32,
    eq: EqProcessor,
    spectrum: SpectrumAnalyzer,
    channel_index: usize,
    frame_sum: f32,
}

impl PcmSource {
    fn apply_seek(&mut self) {
        let nonce = self.state.seek_nonce.load(Ordering::Acquire);
        if nonce == self.applied_seek {
            return;
        }
        self.applied_seek = nonce;
        let ms = self.state.seek_ms.load(Ordering::Acquire);
        if ms == NONE_MS {
            return;
        }
        let frame = (ms as f64 / 1000.0 * f64::from(self.rate)) as u64;
        self.cursor = frame.saturating_mul(u64::from(self.channels));
        self.eq.reset_state();
        self.state.display_ms.store(ms, Ordering::Relaxed);
    }

    fn note_position(&self) {
        if self.state.seek_nonce.load(Ordering::Acquire) != self.applied_seek {
            return;
        }
        let channels = u64::from(self.channels.max(1));
        let ms = (self.cursor as f64 / channels as f64 / f64::from(self.rate) * 1000.0) as u64;
        self.state.display_ms.store(ms, Ordering::Relaxed);
    }

    fn analyze_sample(&mut self, sample: f32) {
        self.lp_state += 0.025 * (sample - self.lp_state);
        self.bass_sq_sum += self.lp_state * self.lp_state;
        self.rms_sq_sum += sample * sample;
        self.block_count += 1;

        let block_size = u32::from(self.channels.max(1)) * 512;
        if self.block_count < block_size {
            return;
        }
        let n = self.block_count as f32;
        let rms = (self.rms_sq_sum / n).sqrt();
        let bass_rms = (self.bass_sq_sum / n).sqrt();
        self.bass_sq_sum = 0.0;
        self.rms_sq_sum = 0.0;
        self.block_count = 0;

        self.avg_bass = self.avg_bass * 0.96 + bass_rms * 0.04;
        let raw_energy = (rms * 4.0).clamp(0.0, 1.0);
        let raw_pulse = ((bass_rms / self.avg_bass.max(0.012)) - 0.72).clamp(0.0, 1.2) / 1.2;

        let e_alpha = if raw_energy > self.smooth_energy { 0.55 } else { 0.14 };
        let p_alpha = if raw_pulse > self.smooth_pulse { 0.68 } else { 0.16 };
        self.smooth_energy += e_alpha * (raw_energy - self.smooth_energy);
        self.smooth_pulse += p_alpha * (raw_pulse - self.smooth_pulse);

        self.state
            .energy_bits
            .store(self.smooth_energy.to_bits(), Ordering::Relaxed);
        self.state
            .pulse_bits
            .store(self.smooth_pulse.to_bits(), Ordering::Relaxed);
    }
}

impl Iterator for PcmSource {
    type Item = f32;

    fn next(&mut self) -> Option<Self::Item> {
        if self.state.generation.load(Ordering::Acquire) != self.generation {
            return None;
        }
        self.apply_seek();
        let channels = u64::from(self.channels.max(1));
        loop {
            if self.state.generation.load(Ordering::Acquire) != self.generation {
                return None;
            }
            self.apply_seek();
            let guard = self.pcm.inner.lock().expect("pcm");
            if (self.cursor as usize) < guard.samples.len() {
                let raw_sample = guard.samples[self.cursor as usize];
                drop(guard);
                self.cursor += 1;
                if self.channel_index == 0 {
                    self.eq.sync(&self.state.eq);
                }
                let sample = self.eq.process(self.channel_index, raw_sample);
                self.frame_sum += sample;
                self.channel_index += 1;
                if self.channel_index >= self.channels.max(1) as usize {
                    let mono = self.frame_sum / self.channels.max(1) as f32;
                    self.frame_sum = 0.0;
                    self.channel_index = 0;
                    if let Some((levels, peaks)) = self.spectrum.push(mono) {
                        self.state.eq.store_spectrum(&levels, &peaks);
                    }
                }
                self.analyze_sample(sample);
                if self.cursor.is_multiple_of(channels * 256) {
                    self.note_position();
                }
                return Some(sample);
            }
            if guard.finished {
                drop(guard);
                self.note_position();
                if self.state.generation.load(Ordering::Acquire) == self.generation {
                    self.state.playing.store(false, Ordering::SeqCst);
                    self.state.buffering.store(false, Ordering::SeqCst);
                    self.state
                        .finished_gen
                        .store(self.generation, Ordering::SeqCst);
                }
                return None;
            }
            let (next, _) = self
                .pcm
                .cv
                .wait_timeout(guard, Duration::from_millis(150))
                .expect("pcm");
            drop(next);
        }
    }
}

impl Source for PcmSource {
    fn current_span_len(&self) -> Option<usize> {
        None
    }

    fn channels(&self) -> rodio::ChannelCount {
        NonZeroU16::new(self.channels.max(1)).unwrap_or(NonZeroU16::MIN)
    }

    fn sample_rate(&self) -> rodio::SampleRate {
        NonZeroU32::new(self.rate.max(1)).unwrap_or(NonZeroU32::MIN)
    }

    fn total_duration(&self) -> Option<Duration> {
        Some(self.duration)
    }

    fn try_seek(&mut self, pos: Duration) -> Result<(), rodio::source::SeekError> {
        let ms = pos.as_millis() as u64;
        let frame = (ms as f64 / 1000.0 * f64::from(self.rate)) as u64;
        self.cursor = frame.saturating_mul(u64::from(self.channels.max(1)));
        self.eq.reset_state();
        self.state.display_ms.store(ms, Ordering::Relaxed);
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn progressive_wav_plays_before_download_finishes() {
        let wav = crate::synth::synthesize_wav(2, 0.8, 8_000, 1);
        let partial = wav.len() / 4;
        assert!(partial > 128 && partial < wav.len());
        let cancel = Arc::new(AtomicBool::new(false));
        let stream = ByteStream::new(cancel.clone());
        let pcm = GrowingPcm::new();
        let reader = stream.reader();
        let decode_pcm = pcm.clone();
        let decode_cancel = cancel.clone();
        let worker = thread::spawn(move || decode_stream(reader, decode_pcm, "wav", decode_cancel));
        stream.append(&wav[..partial]);
        assert!(
            pcm.wait_for_samples(400, Duration::from_secs(3)),
            "les premiers échantillons doivent arriver avant la fin du fichier"
        );
        assert!(pcm.sample_count() < wav.len());
        stream.append(&wav[partial..]);
        stream.finish();
        worker.join().unwrap().unwrap();
        assert!(pcm.is_finished());
        assert!(pcm.sample_count() > 1_000);
        let guard = pcm.inner.lock().unwrap();
        assert!(guard.samples.iter().any(|sample| sample.abs() > 0.01));
    }
}
