//! Embed every engine definition in ../defs into the binary, in the order given by
//! ../defs/ORDER (one id per line). A definition missing from ORDER, or listed but
//! absent, fails the build, so the list and the folder cannot drift apart.
use convert_case::ccase;
use std::{env, fs, path::PathBuf};

fn main() {
    let manifest_dir = env::var("CARGO_MANIFEST_DIR").expect("manifest dir MUST exist");
    let dir = PathBuf::from(manifest_dir).join("defs");
    let dir = dir.canonicalize().expect("defs not found");
    println!("cargo:rerun-if-changed={}", dir.display());

    let order_names = fs::read_to_string(dir.join("ORDER")).expect("defs/ORDER should exist");

    let vehicle_variants: Vec<&str> = order_names
        .lines()
        .map(str::trim)
        .filter(|l| !l.is_empty() && !l.starts_with('#'))
        .collect();

    let mut on_disk: Vec<String> = fs::read_dir(&dir)
        .expect("directory can be read")
        .filter_map(Result::ok)
        .filter_map(|e| {
            e.file_name()
                .to_str()
                .and_then(|n| n.strip_suffix(".json"))
                .map(str::to_string)
        })
        .collect();
    on_disk.sort();

    for f in &on_disk {
        println!(
            "cargo:rerun-if-changed={}",
            dir.join(format!("{f}.json")).display()
        );

        if !vehicle_variants.contains(&f.as_str()) {
            panic!("defs/{f}.json is not listed in defs/ORDER");
        }
    }

    let mut out = String::from("define_presets! {\n");

    for id in &vehicle_variants {
        let p = dir.join(format!("{id}.json"));
        if !p.is_file() {
            panic!("defs/ORDER lists '{id}' but defs/{id}.json does not exist");
        }

        out.push_str(&format!(
            "    {} => {:?},\n",
            ccase!(pascal, id),
            p.display().to_string()
        ));
    }

    out.push_str("}\n");

    let out_dir = PathBuf::from(env::var("OUT_DIR").expect("OUT_DIR env should exist"));
    fs::write(out_dir.join("presets.rs"), out).expect("variants to write to file");
}
