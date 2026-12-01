//! Dossiers où le jeu peut écrire (réglages, captures…).
//!
//! On n'écrit jamais à côté de l'exécutable : sur macOS, une application `.app`
//! est en lecture seule, et sous Windows `Program Files` aussi.

use std::path::PathBuf;

/// Dossier de données de l'application (créé s'il n'existe pas) :
/// - Windows : `%APPDATA%\<app>`
/// - macOS : `~/Library/Application Support/<app>`
/// - Linux : `$XDG_DATA_HOME/<app>` ou `~/.local/share/<app>`
///
/// Si rien n'est disponible, on retombe sur le dossier courant.
pub fn data_dir(app: &str) -> PathBuf {
    let env = |k: &str| std::env::var_os(k).filter(|v| !v.is_empty()).map(PathBuf::from);
    let base = if cfg!(windows) {
        env("APPDATA")
    } else if cfg!(target_os = "macos") {
        env("HOME").map(|h| h.join("Library").join("Application Support"))
    } else {
        env("XDG_DATA_HOME").or_else(|| env("HOME").map(|h| h.join(".local").join("share")))
    };
    let dir = base.map(|b| b.join(app)).unwrap_or_else(|| PathBuf::from("."));
    if let Err(e) = std::fs::create_dir_all(&dir) {
        log::warn!("Impossible de créer {} : {e}", dir.display());
        return PathBuf::from(".");
    }
    dir
}
