//! Signs an update package. Usage: sign <file>
//! The private key (base64) comes from the `ICOPY_CLAVE_FIRMA` environment variable. Writes two
//! signatures: `<file>.sig` (v1, bytes only), checked by already-installed 0.2.0 builds, and
//! `<file>.sig2` (v2, bytes + filename), required by newer versions.
//! Before writing them, it verifies that the public key embedded in the app accepts them, so
//! nothing is ever published that installations would reject.
use icopia::updater::{public_key, sign, sign_package, valid_package_signature, valid_signature};
use std::path::Path;

fn main() {
    let Some(path) = std::env::args().nth(1) else {
        eprintln!("Usage: sign <file>");
        std::process::exit(2);
    };
    let Ok(private) = std::env::var("ICOPY_CLAVE_FIRMA") else {
        eprintln!("Missing ICOPY_CLAVE_FIRMA environment variable (base64 private key)");
        std::process::exit(1);
    };
    let data = std::fs::read(&path).unwrap_or_else(|e| panic!("cannot read {path}: {e}"));
    let name = Path::new(&path).file_name().and_then(|n| n.to_str()).expect("valid filename");
    let v1 = sign(&private, &data).expect("sign v1");
    let v2 = sign_package(&private, name, &data).expect("sign v2");
    if !valid_signature(&data, &v1, public_key()) || !valid_package_signature(&data, name, &v2, public_key()) {
        eprintln!("Private key does not match recursos/clave_actualizaciones.pub: no signature written");
        std::process::exit(1);
    }
    std::fs::write(format!("{path}.sig"), &v1).expect("write .sig");
    std::fs::write(format!("{path}.sig2"), &v2).expect("write .sig2");
    println!("Signed: {path}.sig and {path}.sig2");
}
