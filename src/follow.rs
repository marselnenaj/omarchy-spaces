//! `[terminals] follow_folder`: a terminal you open in `home`, in a folder
//! that is a space's, goes to that space. `space watch` does it, once a new
//! terminal's shell says where it is (`watch.rs`).

use std::collections::{BTreeMap, HashMap, HashSet};
use std::path::{Component, Path};
use std::time::{Duration, Instant};

use crate::paths;

/// How long a new window may take to say its folder before it's left where
/// it is, as a window that isn't a terminal never does.
const PATIENCE: Duration = Duration::from_secs(5);

/// A space a terminal can follow its folder to: its id, its name and its own
/// folder, if it has one.
pub struct Target<'a> {
    pub id: &'a str,
    pub label: &'a str,
    pub folder: Option<&'a Path>,
}

/// The space a terminal in `folder` belongs in, by its id: the one whose
/// folder, or a pattern for it in `[terminals] folders`, says the most about
/// it, counting the parts of the folder each matches. The home folder itself
/// says nothing, so a space there, or a terminal there, never moves.
pub fn space_for(
    folder: &Path,
    spaces: &[Target<'_>],
    patterns: &BTreeMap<String, String>,
) -> Option<String> {
    let home = paths::home();
    if folder == home {
        return None;
    }
    let mut best: Option<(usize, String)> = None;
    let mut consider = |pattern: &Path, id: &str| {
        if pattern == home {
            return;
        }
        if let Some(score) = matches(pattern, folder)
            && best.as_ref().is_none_or(|(most, _)| score > *most)
        {
            best = Some((score, id.to_string()));
        }
    };
    for space in spaces {
        if let Some(own) = space.folder {
            consider(own, space.id);
        }
    }
    for (pattern, name) in patterns {
        if let Some(space) = spaces.iter().find(|s| s.label == name || s.id == name) {
            consider(&expand(pattern), space.id);
        }
    }
    best.map(|(_, id)| id)
}

/// `~` and `~/…` as the home folder.
fn expand(pattern: &str) -> std::path::PathBuf {
    match pattern.strip_prefix('~') {
        Some("") => paths::home(),
        Some(rest) if rest.starts_with('/') => paths::home().join(&rest[1..]),
        _ => pattern.into(),
    }
}

/// How many parts of `folder` `pattern` covers, when it is the folder or one
/// it is in; `*` in a part matches any run of characters.
fn matches(pattern: &Path, folder: &Path) -> Option<usize> {
    let parts = |path: &Path| -> Vec<String> {
        path.components()
            .filter_map(|c| match c {
                Component::Normal(part) => Some(part.to_string_lossy().into_owned()),
                _ => None,
            })
            .collect()
    };
    let (pattern, folder) = (parts(pattern), parts(folder));
    (pattern.len() <= folder.len() && pattern.iter().zip(&folder).all(|(p, f)| glob(p, f)))
        .then_some(pattern.len())
}

/// Whether `text` matches `pattern`, where `*` stands for any characters.
fn glob(pattern: &str, text: &str) -> bool {
    let Some((first, rest)) = pattern.split_once('*') else {
        return pattern == text;
    };
    let Some(mut text) = text.strip_prefix(first) else {
        return false;
    };
    let mut pieces: Vec<&str> = rest.split('*').collect();
    let last = pieces.pop().unwrap_or("");
    for piece in pieces {
        match text.find(piece) {
            Some(at) => text = &text[at + piece.len()..],
            None => return false,
        }
    }
    text.len() >= last.len() && text.ends_with(last)
}

/// The windows `space watch` has yet to decide about: those opened since it
/// started, until their shell says where they are, or they've waited long
/// enough.
#[derive(Default)]
pub struct Newcomers {
    /// Windows already there, or decided about.
    settled: HashSet<String>,
    /// New windows, and when they were first seen.
    waiting: HashMap<String, Instant>,
    started: bool,
}

/// What to do with a new window.
#[derive(Debug, PartialEq, Eq)]
pub enum Decision {
    /// Not yet: its shell hasn't said where it is.
    Wait,
    /// Leave it where it is.
    Stay,
    /// Send it to this space.
    Move(String),
}

impl Newcomers {
    /// Takes in the windows there are now, by address: the first time, all of
    /// them as already there.
    pub fn see<'a>(&mut self, addresses: impl IntoIterator<Item = &'a str>, now: Instant) {
        let present: HashSet<&str> = addresses.into_iter().collect();
        self.settled.retain(|a| present.contains(a.as_str()));
        self.waiting.retain(|a, _| present.contains(a.as_str()));
        for address in present {
            if !self.started {
                self.settled.insert(address.to_string());
            } else if !self.settled.contains(address) {
                self.waiting.entry(address.to_string()).or_insert(now);
            }
        }
        self.started = true;
    }

    /// The new windows still waiting.
    pub fn waiting(&self) -> impl Iterator<Item = &str> {
        self.waiting.keys().map(String::as_str)
    }

    /// Settles a new window by `decide`, unless that says to wait and it
    /// hasn't waited long enough yet. What comes back is to be done.
    pub fn settle(&mut self, address: &str, decision: Decision, now: Instant) -> Decision {
        let Some(since) = self.waiting.get(address) else {
            return Decision::Stay;
        };
        if decision == Decision::Wait {
            if now.duration_since(*since) < PATIENCE {
                return Decision::Wait;
            }
            self.waiting.remove(address);
            self.settled.insert(address.to_string());
            return Decision::Stay;
        }
        self.waiting.remove(address);
        self.settled.insert(address.to_string());
        decision
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn target<'a>(id: &'a str, label: &'a str, folder: Option<&'a Path>) -> Target<'a> {
        Target { id, label, folder }
    }

    #[test]
    fn globs_within_a_name() {
        assert!(glob("bogen", "bogen"));
        assert!(!glob("bogen", "bogen-site"));
        assert!(glob("bogen*", "bogen-site"));
        assert!(glob("*-site", "bogen-site"));
        assert!(glob("a*b*c", "a-x-b-y-c"));
        assert!(!glob("a*b*c", "a-x-c"));
    }

    #[test]
    fn a_folder_goes_to_the_space_that_says_most_about_it() {
        let home = paths::home();
        let mesh = home.join("Work/mesh");
        let spaces = [
            target("s1", "Mesh", Some(&mesh)),
            target("s2", "Bogen", None),
            target("s3", "Notes", Some(&home)),
        ];
        let patterns = BTreeMap::from([
            ("~/Work/bogen*".to_string(), "Bogen".to_string()),
            ("~/Work/mesh/web".to_string(), "s2".to_string()),
            ("~/Work/gone".to_string(), "Nobody".to_string()),
        ]);
        let space = |path: &str| space_for(&home.join(path), &spaces, &patterns);
        assert_eq!(
            space("Work/mesh/api").as_deref(),
            Some("s1"),
            "its own folder"
        );
        assert_eq!(
            space("Work/mesh/web/src").as_deref(),
            Some("s2"),
            "the longer match"
        );
        assert_eq!(space("Work/bogen-site").as_deref(), Some("s2"), "a pattern");
        assert_eq!(space("Work/gone"), None, "a pattern for no space");
        assert_eq!(space("Work/other"), None);
        assert_eq!(
            space_for(&home, &spaces, &patterns),
            None,
            "home moves nothing"
        );
    }

    #[test]
    fn only_windows_opened_since_it_started_are_decided() {
        let now = Instant::now();
        let mut newcomers = Newcomers::default();
        newcomers.see(["0xa"], now);
        assert_eq!(newcomers.waiting().count(), 0, "already there");

        newcomers.see(["0xa", "0xb"], now);
        assert_eq!(newcomers.waiting().collect::<Vec<_>>(), ["0xb"]);
        assert_eq!(newcomers.settle("0xb", Decision::Wait, now), Decision::Wait);
        let later = now + PATIENCE;
        assert_eq!(
            newcomers.settle("0xb", Decision::Wait, later),
            Decision::Stay,
            "waited enough"
        );
        assert_eq!(newcomers.waiting().count(), 0);

        newcomers.see(["0xa", "0xb", "0xc"], later);
        let to = Decision::Move("s1".into());
        assert_eq!(
            newcomers.settle("0xc", to, later),
            Decision::Move("s1".into())
        );
        assert_eq!(
            newcomers.settle("0xc", Decision::Move("s1".into()), later),
            Decision::Stay,
            "once"
        );
    }
}
