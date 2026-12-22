//! Intègre dans l'exécutable tous les `.glb` de `assets/models/`
//! (rien à livrer à côté du jeu).

use std::{env, fs, path::Path};

fn main() {
    println!("cargo:rerun-if-changed=build.rs");
    println!("cargo:rerun-if-changed=assets/models");
    let dir = Path::new(&env::var("CARGO_MANIFEST_DIR").unwrap()).join("assets/models");
    let mut files: Vec<_> = fs::read_dir(&dir)
        .map(|entries| entries.flatten().map(|e| e.path()).collect())
        .unwrap_or_default();
    files.retain(|p| p.extension().is_some_and(|e| e.eq_ignore_ascii_case("glb")));
    files.sort();
    let mut code = String::from("pub static EMBEDDED: &[(&str, &[u8])] = &[\n");
    for path in &files {
        let name = path.file_stem().unwrap().to_string_lossy().to_lowercase();
        code += &format!("    ({name:?}, include_bytes!({:?})),\n", path.to_string_lossy());
    }
    code += "];\n";
    fs::write(Path::new(&env::var("OUT_DIR").unwrap()).join("models.rs"), code).unwrap();
}
