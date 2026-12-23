// SPDX-License-Identifier: MPL-2.0
//! Working out the matrix: each feature's requirements against a pair's facts.

use std::collections::HashMap;

use g7link_protocol::{DeviceId, messages::PowerLevel};

use super::{
    CapabilityMatrix, DeviceFacts, FeatureDef, FeatureState, Requirement, Role, Unlock, UnsupportedReason,
    Upgrade, UpgradeAction,
    registry::{ANDROID_PAIR_FEATURES, FEATURES},
    toggle_default,
};
use crate::events::ConnectionPath;

/// Inputs for one pair.
#[derive(Debug, Clone, Copy)]
pub struct MatrixInputs<'a> {
    pub local: &'a DeviceFacts,
    pub peer: &'a DeviceFacts,
    /// Connection paths that are enabled on this device.
    pub paths: &'a [ConnectionPath],
    /// The user's per-device toggles; missing ones use their default.
    pub toggles: &'a HashMap<String, bool>,
}

/// Computes the state of every feature in [`FEATURES`] and
/// [`ANDROID_PAIR_FEATURES`] for one pair: the first for a phone (or
/// tablet) and a PC, the second for two Android devices; the other list is
/// Unsupported for the pair.
pub fn compute(device: DeviceId, inputs: MatrixInputs<'_>) -> CapabilityMatrix {
    let (local, peer) = (inputs.local, inputs.peer);
    let pc_pair = match (local.role(), peer.role()) {
        (Some(Role::Phone), Some(Role::Desktop)) => Some((local, peer)),
        (Some(Role::Desktop), Some(Role::Phone)) => Some((peer, local)),
        _ => None,
    };
    let android_pair = local.os == "android" && peer.os == "android";
    let run = |list: &'static [FeatureDef], applies: Option<(&DeviceFacts, &DeviceFacts)>| {
        list.iter()
            .map(|def| {
                let state = match applies {
                    Some((phone, desktop)) => {
                        let ctx = Context {
                            phone,
                            desktop,
                            local,
                            peer,
                            paths: inputs.paths,
                            toggles: inputs.toggles,
                        };
                        evaluate(def, &ctx)
                    }
                    None => FeatureState::Unsupported { reason: UnsupportedReason::DeviceKinds },
                };
                (def.id, state)
            })
            .collect::<Vec<_>>()
    };
    // In a pair of Android devices, "phone" requirements are about the
    // other device (and its Android version).
    let mut features = run(FEATURES, pc_pair);
    features.extend(run(ANDROID_PAIR_FEATURES, android_pair.then_some((peer, local))));
    let features = features.into_iter().collect();
    CapabilityMatrix { device, features }
}

struct Context<'a> {
    phone: &'a DeviceFacts,
    desktop: &'a DeviceFacts,
    local: &'a DeviceFacts,
    peer: &'a DeviceFacts,
    paths: &'a [ConnectionPath],
    toggles: &'a HashMap<String, bool>,
}

/// The outcome of checking one requirement.
enum Check {
    Met,
    Unlockable(Upgrade),
    Impossible(UnsupportedReason),
}

/// Basic < Assist < Elevated. Desktops and unknown values count as Basic.
fn power_rank(level: PowerLevel) -> u8 {
    match level {
        PowerLevel::Assist => 1,
        PowerLevel::Elevated => 2,
        PowerLevel::Basic | PowerLevel::NotApplicable | PowerLevel::Unknown => 0,
    }
}

fn check(req: &Requirement, ctx: &Context<'_>) -> Check {
    match *req {
        Requirement::Cap { role, id, unlock } => {
            let facts = match role {
                Role::Phone => ctx.phone,
                Role::Desktop => ctx.desktop,
            };
            if facts.caps.contains(id) {
                return Check::Met;
            }
            match unlock {
                Unlock::Power(level) if power_rank(ctx.phone.power) < power_rank(level) => {
                    Check::Unlockable(Upgrade::new(UpgradeAction::RaisePower(level)))
                }
                Unlock::Power(_) => Check::Impossible(UnsupportedReason::NotOnThisDevice),
                Unlock::Permission(p) => Check::Unlockable(Upgrade::new(UpgradeAction::GrantPermission(p))),
                Unlock::Addon(addon) => Check::Unlockable(Upgrade::new(UpgradeAction::EnableAddon(addon))),
                Unlock::UpdateApp => Check::Unlockable(Upgrade::new(UpgradeAction::UpdateApp(role))),
            }
        }
        Requirement::Peer { id, unlock } | Requirement::Here { id, unlock } => {
            let facts = if matches!(req, Requirement::Peer { .. }) { ctx.peer } else { ctx.local };
            if facts.caps.contains(id) {
                return Check::Met;
            }
            let role = facts.role().unwrap_or(Role::Phone);
            match unlock {
                Unlock::Permission(p) => Check::Unlockable(Upgrade::new(UpgradeAction::GrantPermission(p))),
                Unlock::Addon(addon) => Check::Unlockable(Upgrade::new(UpgradeAction::EnableAddon(addon))),
                Unlock::Power(_) | Unlock::UpdateApp => {
                    Check::Unlockable(Upgrade::new(UpgradeAction::UpdateApp(role)))
                }
            }
        }
        Requirement::PowerAtLeast(level) => {
            if power_rank(ctx.phone.power) >= power_rank(level) {
                Check::Met
            } else {
                Check::Unlockable(Upgrade::new(UpgradeAction::RaisePower(level)))
            }
        }
        // An unparseable version doesn't block a feature: the phone only
        // advertises capabilities it can actually provide.
        Requirement::AndroidAtLeast(needs) => match ctx.phone.android_release() {
            Some(release) if release < needs => Check::Impossible(UnsupportedReason::AndroidTooOld { needs }),
            _ => Check::Met,
        },
        Requirement::Path(path) => {
            if ctx.paths.contains(&path) {
                Check::Met
            } else {
                Check::Unlockable(Upgrade::new(UpgradeAction::EnablePath(path)))
            }
        }
        Requirement::DeviceToggle(toggle) => {
            let on = ctx.toggles.get(toggle).copied().or_else(|| toggle_default(toggle)).unwrap_or(false);
            if on {
                Check::Met
            } else {
                Check::Unlockable(Upgrade::new(UpgradeAction::EnableDeviceToggle(toggle)))
            }
        }
    }
}

/// Lowest-effort upgrade among unmet requirements, and the first reason the
/// set can't be met at all.
struct Summary {
    met: bool,
    upgrade: Option<Upgrade>,
    impossible: Option<UnsupportedReason>,
}

fn summarize(requires: &[Requirement], ctx: &Context<'_>) -> Summary {
    let mut summary = Summary { met: true, upgrade: None, impossible: None };
    for req in requires {
        match check(req, ctx) {
            Check::Met => {}
            Check::Unlockable(upgrade) => {
                summary.met = false;
                // Keep the first of equally easy upgrades (declaration order).
                if summary.upgrade.is_none_or(|best| upgrade.effort < best.effort) {
                    summary.upgrade = Some(upgrade);
                }
            }
            Check::Impossible(reason) => {
                summary.met = false;
                summary.impossible.get_or_insert(reason);
            }
        }
    }
    summary
}

/// Picks the state (docs/architecture/capabilities.md, "How a state is chosen"):
/// Available if everything holds; else Partial if the weaker set holds (part
/// of the feature works even if the rest never will); else Unsupported if
/// something can't be met on this pair; else Locked with the easiest upgrade.
fn evaluate(def: &FeatureDef, ctx: &Context<'_>) -> FeatureState {
    let full = summarize(def.requires, ctx);
    if full.met {
        return FeatureState::Available;
    }
    if let Some(partial) = def.partial
        && summarize(partial.requires, ctx).met
    {
        let upgrade = if full.impossible.is_some() { None } else { full.upgrade };
        return FeatureState::Partial { limit: partial.limit, upgrade };
    }
    match (full.impossible, full.upgrade) {
        (Some(reason), _) => FeatureState::Unsupported { reason },
        (None, Some(upgrade)) => FeatureState::Locked { upgrade },
        // Unreachable: an unmet set has an upgrade or a reason.
        (None, None) => FeatureState::Unsupported { reason: UnsupportedReason::NotOnThisDevice },
    }
}
