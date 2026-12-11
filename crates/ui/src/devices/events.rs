//! The device edits as app events (`AppEvent::Device`): the chain view, the
//! browser and the devices' own controls send these; the app applies them to
//! the arrangement and commits, so each add, remove, move and switch is one
//! undo step. A parameter dragged inside a gesture is one step at its end
//! (the app's commit waits for the gesture).

use crate::automation::AutoOwner;
use crate::state::Arrangement;

use super::Kind;

/// One edit of a device chain. `owner` is a track (by its id) or Main.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum DeviceEvent {
    /// A new device (defaults, on) at `at` in its list (`None`: the end).
    Add { owner: AutoOwner, kind: Kind, at: Option<usize> },
    /// Delete device `id` (Live: Delete on its title bar).
    Remove { owner: AutoOwner, id: u32 },
    /// Drag device `id` to place `at` of its list in `to`'s chain (the same
    /// chain: a reorder; `at` counts the list without the device).
    Move { from: AutoOwner, id: u32, to: AutoOwner, at: usize },
    /// The device's on/off switch (Live's Activator).
    SetOn { owner: AutoOwner, id: u32, on: bool },
    /// Parameter `param` (an index into the kind's table) of device `id`.
    SetParam { owner: AutoOwner, id: u32, param: usize, value: f32 },
}

/// Applies `e` to the arrangement; whether the document changed (an edit
/// that can't apply, or changes nothing, changes nothing).
pub fn apply(a: &mut Arrangement, e: &DeviceEvent) -> bool {
    match *e {
        DeviceEvent::Add { owner, kind, at } => a.add_device(owner, kind, at).is_some(),
        // A device's automation goes with it, in the same edit (one undo
        // step; device-chain spec §6), so a new device that later gets its
        // id starts with none.
        DeviceEvent::Remove { owner, id } => {
            let gone = a.remove_device(owner, id).is_some();
            if gone {
                a.automation.device_gone(owner, id);
            }
            gone
        }
        DeviceEvent::Move { from, id, to, at } => {
            let before = (a.chain(from).cloned(), a.chain(to).cloned());
            match a.move_device(from, id, to, at) {
                Some(new_id) => {
                    a.automation.device_moved(from, id, to, new_id);
                    (a.chain(from).cloned(), a.chain(to).cloned()) != before
                }
                None => false,
            }
        }
        DeviceEvent::SetOn { owner, id, on } => a.set_device_on(owner, id, on),
        DeviceEvent::SetParam { owner, id, param, value } => a.set_device_param(owner, id, param, value),
    }
}

#[cfg(test)]
#[path = "events_tests.rs"]
mod tests;

#[cfg(test)]
#[path = "events_ids_tests.rs"]
mod ids_tests;
