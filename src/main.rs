//! Loop, client musical pour Navidrome.

slint::include_modules!();

mod controller;
mod mpris;

fn main() {
    if let Err(err) = controller::run() {
        eprintln!("loop : {err}");
        std::process::exit(1);
    }
}
