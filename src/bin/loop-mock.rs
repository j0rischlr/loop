//! Serveur Subsonic de démonstration. Identifiants : demo / demo.

fn main() {
    let mut port = 4533u16;
    let mut args = std::env::args().skip(1);
    while let Some(arg) = args.next() {
        match arg.as_str() {
            "--port" => {
                let Some(value) = args.next() else {
                    eprintln!("Indiquez un port après --port.");
                    std::process::exit(2);
                };
                match value.parse() {
                    Ok(parsed) => port = parsed,
                    Err(_) => {
                        eprintln!("Port invalide.");
                        std::process::exit(2);
                    }
                }
            }
            "--help" | "-h" => {
                println!("loop-mock — serveur Subsonic de démonstration\n\nUsage : loop-mock [--port 4533]\nCompte : demo / demo");
                return;
            }
            other => {
                eprintln!("Option inconnue : {other}");
                std::process::exit(2);
            }
        }
    }
    println!("Serveur de démonstration sur http://127.0.0.1:{port} (demo / demo)");
    if let Err(err) = loop_core::mock::serve_forever(port) {
        eprintln!("{err}");
        std::process::exit(1);
    }
}
