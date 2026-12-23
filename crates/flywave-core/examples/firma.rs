//! Firma las versiones de Fly Wave. La clave privada vive fuera del repositorio.
//!
//!   firma clave   <archivo de clave>                      crea la clave y muestra la pública
//!   firma archivo <archivo de clave> <versión> <archivo>  escribe <archivo>.sig
use ring::{
    digest::{digest, SHA256},
    rand::SystemRandom,
    signature::{Ed25519KeyPair, KeyPair},
};
use flywave_core::release::{hex, message, unhex, verify};
use std::{fs, io::Write};

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let args: Vec<&str> = args.iter().map(String::as_str).collect();
    match args[..] {
        ["clave", key] => {
            let pkcs8 = Ed25519KeyPair::generate_pkcs8(&SystemRandom::new()).expect("clave");
            // Nunca pisa una clave: sin la anterior nadie podría actualizar.
            let mut file = fs::File::create_new(key).expect("la clave ya existe o no se puede crear");
            file.write_all(hex(pkcs8.as_ref()).as_bytes()).expect("clave");
            let pair = Ed25519KeyPair::from_pkcs8(pkcs8.as_ref()).expect("clave");
            println!("{}", hex(pair.public_key().as_ref()));
        }
        ["archivo", key, version, path] => {
            let pkcs8 = unhex(&fs::read_to_string(key).expect("no se puede leer la clave"));
            let pair = Ed25519KeyPair::from_pkcs8(&pkcs8.expect("clave dañada")).expect("clave dañada");
            let sum = hex(digest(&SHA256, &fs::read(path).expect("archivo")).as_ref());
            let signature = hex(pair.sign(message(version, &sum).as_bytes()).as_ref());
            assert!(verify(version, &sum, &signature), "la clave no es la que espera la app");
            fs::write(format!("{path}.sig"), signature + "\n").expect("firma");
            println!("Firmado: {path}.sig");
        }
        _ => panic!("uso: firma clave <clave> | firma archivo <clave> <versión> <archivo>"),
    }
}
