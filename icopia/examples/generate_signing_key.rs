//! Generates the update signing key. Usage: generate_signing_key <private-file>
//! Writes the PRIVATE key (base64) to that file — which must not be committed to the repo — and
//! prints only the PUBLIC key, which goes into `recursos/clave_actualizaciones.pub`. Refuses to
//! overwrite an existing file.
use base64::{engine::general_purpose::STANDARD, Engine};
use std::io::Write;

fn main() {
    let Some(path) = std::env::args().nth(1) else {
        eprintln!("Usage: generate_signing_key <private-file>");
        std::process::exit(2);
    };
    let mut seed = [0u8; 32];
    getrandom::getrandom(&mut seed).expect("system RNG failed");
    let private = STANDARD.encode(seed);
    let mut f = match std::fs::OpenOptions::new().write(true).create_new(true).open(&path) {
        Ok(f) => f,
        Err(e) => {
            eprintln!("Not writing {path}: {e} (refusing to overwrite existing file)");
            std::process::exit(1);
        }
    };
    f.write_all(private.as_bytes()).expect("write key");
    println!("{}", icopia::updater::public_key_of(&private).unwrap());
}
