//! Embed every engine definition in ../defs into the binary, in the order given by
//! ../defs/ORDER (one id per line). A definition missing from ORDER, or listed but
//! absent, fails the build, so the list and the folder cannot drift apart.
use std::{env, fs, path::PathBuf};

fn main() {
    let manifest_dir = env::var("CARGO_MANIFEST_DIR").expect("manifest dir MUST exist");
    let dir = PathBuf::from(manifest_dir).join("defs");
    let dir = dir.canonicalize().expect("defs not found");
    println!("cargo:rerun-if-changed={}", dir.display());

    let order = fs::read_to_string(dir.join("ORDER")).expect("defs/ORDER should exist");

    let ids: Vec<&str> = order
        .lines()
        .map(|l| l.trim())
        .filter(|l| !l.is_empty() && !l.starts_with('#'))
        .collect();

    let mut on_disk: Vec<String> = fs::read_dir(&dir)
        .expect("directory can be read")
        .filter_map(|e| e.ok())
        .filter_map(|e| {
            e.file_name()
                .to_str()
                .and_then(|n| n.strip_suffix(".json"))
                .map(|s| s.to_string())
        })
        .collect();
    on_disk.sort();

    for f in &on_disk {
        println!(
            "cargo:rerun-if-changed={}",
            dir.join(format!("{f}.json")).display()
        );

        if !ids.contains(&f.as_str()) {
            panic!("defs/{f}.json is not listed in defs/ORDER");
        }
    }

    let mut out = String::from("pub const DEFS: &[(&str, &str)] = &[\n");

    for id in &ids {
        let p = dir.join(format!("{id}.json"));
        if !p.is_file() {
            panic!("defs/ORDER lists '{id}' but defs/{id}.json does not exist");
        }

        out.push_str(&format!(
            "    ({:?}, include_str!({:?})),\n",
            id,
            p.display().to_string()
        ));
    }

    out.push_str("];\n");

    let out_dir = env::var("OUT_DIR").expect("OUT_DIR env should exist");
    let write_path = PathBuf::from(out_dir).join("defs.rs");

    fs::write(write_path, out).expect("file to write cleanly");
}
