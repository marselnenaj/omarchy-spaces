//! External status reporting: `space status set` and `space status clear`.
//!
//! Writes ephemeral JSON reports under `$XDG_RUNTIME_DIR/omarchy-spaces/status/`
//! that `space watch` merges alongside built-in adapters. Accepts Spaces' own
//! words (`working`, `waiting`, `done`, `idle`) and OSC 7501's (`blocked`,
//! `error`, `clear`).

use anyhow::{Result, bail};

use crate::context;
use crate::hypr::Hypr;
use crate::live;
use crate::name::HOME;
use crate::paths;
use crate::status::{self, Input, Target};

/// What `space status set` / `clear` targets.
#[derive(Debug, Default)]
pub struct StatusTarget {
    /// Target a space by name or id.
    pub space: Option<String>,
    /// Target a Hyprland window by address (`0x55a4...`).
    pub window: Option<String>,
    /// Target (or bind cleanup to) a process by PID.
    pub pid: Option<u32>,
}

/// `space status set <state> [-s <space> | -w <window>] [--pid <pid>]`.
pub fn status_set(state: String, target: StatusTarget) -> Result<()> {
    let input = Input::parse(&state)?;
    let Some(word) = input.word() else {
        return status_clear(target);
    };
    let (resolved, owner) = resolve_target(target, true)?;
    status::write_report(&paths::status_dir(), &resolved, word, owner)
}

/// `space status clear [-s <space> | -w <window>] [--pid <pid>]`.
pub fn status_clear(target: StatusTarget) -> Result<()> {
    let (resolved, _) = resolve_target(target, false)?;
    status::clear_report(&paths::status_dir(), &resolved)
}

fn resolve_target(
    target: StatusTarget,
    require_live_pid: bool,
) -> Result<(Target, Option<(u32, String)>)> {
    if target.space.is_some() && target.window.is_some() {
        bail!("use either --space or --window, not both");
    }
    let owner = match target.pid {
        Some(pid) if require_live_pid => {
            let Some(started) = status::process_started(pid) else {
                bail!("no running process with pid {pid}");
            };
            Some((pid, started))
        }
        Some(pid) => status::process_started(pid).map(|started| (pid, started)),
        None => None,
    };

    if let Some(raw) = target.window {
        return Ok((Target::Window(status::clean_window(&raw)?), owner));
    }
    if let Some(raw) = target.space {
        let hypr = Hypr::from_env()?;
        let (rows, _) = live::load_rows(Some(&hypr))?;
        let id = live::resolve(&rows, &raw)?;
        return Ok((Target::Space(id), owner));
    }
    if let Some(pid) = target.pid {
        return Ok((Target::Pid(pid), owner));
    }

    // No explicit target: act on the caller's window (or space via SPACE_ID),
    // falling back to the focused window/space.
    let hypr = Hypr::from_env()?;
    let (snapshot, live) = live::inspect(&hypr)?;
    if let Some(caller) = context::resolve(&snapshot, Some(&live)) {
        return match caller.window {
            Some(addr) => Ok((Target::Window(addr), owner)),
            None => Ok((Target::Space(caller.space), owner)),
        };
    }
    if let Some(addr) = hypr.active_window_address().ok().flatten() {
        return Ok((Target::Window(addr), owner));
    }
    let space = snapshot.active().unwrap_or(HOME).to_string();
    Ok((Target::Space(space), owner))
}
