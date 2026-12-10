// SPDX-License-Identifier: AGPL-3.0-or-later
//! Facts the About card prints, in one place so the card and the startup line agree.

/// The pinned HFW revision this build was linked against, as seven characters.
///
/// The engine is a git dependency, so the revision lives in `Cargo.lock` rather than in the
/// source: this reads the lock's `source` line for `hfw-engine` and takes the `rev=` from it. The
/// engine's own version number is printed beside it, because "0.8.0" is what a person recognises
/// and the commit is what a bug report needs.
pub fn engine() -> String {
    let lock = include_str!("../../../Cargo.lock");
    let mut version = "unknown";
    let mut revision = "unknown";
    let mut in_engine = false;
    for line in lock.lines() {
        let line = line.trim();
        if line == "name = \"hfw-engine\"" {
            in_engine = true;
            continue;
        }
        if !in_engine {
            continue;
        }
        if let Some(rest) = line.strip_prefix("version = ") {
            version = rest.trim().trim_matches('"');
        }
        if let Some(source) = line.strip_prefix("source = ") {
            let source = source.trim().trim_matches('"');
            if let Some(at) = source.split("rev=").nth(1) {
                revision = &at[..at.len().min(7)];
            }
            break;
        }
    }
    if revision == "unknown" {
        return version.to_owned();
    }
    format!("{version} ({revision})")
}

/// Which engine draws the printer's page, as the build was configured.
pub fn page_engine() -> &'static str {
    if cfg!(feature = "cef") {
        "Chromium (CEF)"
    } else {
        "WebKit frame bridge"
    }
}

/// The profile this binary was compiled in.
pub fn build_profile() -> &'static str {
    if cfg!(debug_assertions) {
        "debug"
    } else {
        "release"
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_engine_line_names_the_pinned_revision_out_of_the_lock_file() {
        // Seven characters of a commit and the engine's own version: the two things a bug
        // report quotes, read from the file that actually decides what was built.
        let engine = engine();
        assert_ne!(engine, "unknown", "Cargo.lock has no hfw-engine entry");
        assert!(
            engine.contains('(') && engine.ends_with(')'),
            "the revision is parenthesised: {engine}"
        );
        let revision = engine
            .split('(')
            .nth(1)
            .and_then(|rest| rest.split(')').next())
            .expect("a revision");
        assert_eq!(revision.len(), 7, "{revision} is not seven characters");
    }

    #[test]
    fn the_page_engine_line_matches_the_feature() {
        assert_eq!(cfg!(feature = "cef"), page_engine().starts_with("Chromium"));
    }
}
