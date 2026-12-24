// SPDX-License-Identifier: GPL-3.0-or-later
//! The log's line about a phone's sound that played here: how late it came,
//! what was missing and how this PC kept up, over which link. It's written when
//! the sound ends, and now and then while it's poor.

use g7link_core::{ConnectionPath, DeviceId, LinkState};

use crate::{
    core_host,
    sys::audio_out::{GAPS_MS, LATE_MS, PlayFigures, Report, ReportWhy},
};

/// Writes down how `device`'s sound plays; `label` says which sound it is.
pub fn report_for(label: &'static str, device: DeviceId) -> Report {
    let parts_before = rpc_parts(device);
    Box::new(move |why, figures| {
        let figures = *figures;
        let write = move || {
            let parts = rpc_parts(device).saturating_sub(parts_before);
            let line = line(why, label, device, link(device), parts, &figures);
            tracing::info!(target: "g7link::sound", "sound played {line}");
        };
        // The player's thread doesn't wait for the state or the log.
        if core_host::try_host().is_some() {
            core_host::spawn(async move { write() });
        } else {
            write();
        }
    })
}

/// How many parts of long answers came from `device` in this session. They
/// share the link with the sound.
fn rpc_parts(device: DeviceId) -> u64 {
    core_host::node()
        .and_then(|node| node.wire_counters(device))
        .map_or(0, |counters| counters.parts_received)
}

/// How `device` is connected, and the round trip in milliseconds.
fn link(device: DeviceId) -> (&'static str, u32) {
    let link =
        core_host::try_host().and_then(|host| host.hub.read(|s| s.device(&device).map(|d| d.link.clone())));
    let Some(LinkState::Online { path, rtt_ms }) = link else { return ("none", 0) };
    let path = match path {
        ConnectionPath::Lan => "lan",
        ConnectionPath::Usb => "usb",
        ConnectionPath::Relay => "relay",
        ConnectionPath::Tailscale => "tailscale",
    };
    (path, rtt_ms)
}

fn line(
    why: ReportWhy,
    label: &str,
    device: DeviceId,
    (path, rtt): (&str, u32),
    rpc_parts: u64,
    f: &PlayFigures,
) -> String {
    let why = match why {
        ReportWhy::Bad => "bad",
        ReportWhy::Ended => "ended",
    };
    let about = format!(
        "why={why} for={label} device={} secs={} backend={} fmt={}x{} path={path} rtt={rtt}",
        device.short(),
        f.secs,
        f.backend,
        f.rate,
        f.channels,
    );
    let arrived = format!(
        "packets={} bytes={} refused={} cut={} gaps={} gap_max={} lag_max={} src_short={}",
        f.packets,
        f.bytes,
        f.refused,
        f.cut,
        counted(&GAPS_MS, &f.gaps),
        f.gap_max_ms,
        f.lag_max_ms,
        f.src_short_ms,
    );
    let held = format!(
        "level={}/{}/{} hold_max={} underruns={} quiet={} silence_ms={} trims={} trimmed_ms={} stretched={} \
         squeezed={}",
        f.level_min_ms,
        f.level_avg_ms,
        f.level_max_ms,
        f.hold_max_ms,
        f.underruns,
        f.underruns_quiet,
        f.silence_ms,
        f.trims,
        f.trimmed_ms,
        f.stretched,
        f.squeezed,
    );
    let written = format!(
        "late={} late_max={} write_max={} pipe_max={} restarts={}",
        counted(&LATE_MS, &f.late),
        f.late_max_ms,
        f.write_max_ms,
        f.pipe_max_ms,
        f.restarts,
    );
    format!("{about} {arrived} {held} {written} rpc_parts={rpc_parts}")
}

/// `30:4,60:1`: how many were over each limit.
fn counted(limits: &[u64], counts: &[u32]) -> String {
    let each = limits.iter().zip(counts).map(|(limit, count)| format!("{limit}:{count}"));
    each.collect::<Vec<_>>().join(",")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_line_says_everything_in_one_go() {
        let figures = PlayFigures {
            secs: 61,
            rate: 48_000,
            channels: 2,
            packets: 6_100,
            bytes: 11_712_000,
            gaps: [4, 1, 0, 0, 0],
            gap_max_ms: 95,
            level_min_ms: 10,
            level_avg_ms: 41,
            level_max_ms: 90,
            hold_max_ms: 115,
            late: [3, 0, 0],
            ..PlayFigures::default()
        };
        let device = DeviceId([7; 32]);
        let line = line(ReportWhy::Ended, "apps", device, ("lan", 12), 5, &figures);
        let expected = format!(
            "why=ended for=apps device={} secs=61 backend=none fmt=48000x2 path=lan rtt=12 packets=6100 \
             bytes=11712000 refused=0 cut=0 gaps=30:4,60:1,120:0,250:0,500:0 gap_max=95 lag_max=0 src_short=0 \
             level=10/41/90 hold_max=115 underruns=0 quiet=0 silence_ms=0 trims=0 trimmed_ms=0 stretched=0 \
             squeezed=0 late=10:3,20:0,50:0 late_max=0 write_max=0 pipe_max=0 restarts=0 rpc_parts=5",
            device.short(),
        );
        assert_eq!(line, expected);
    }

    #[test]
    fn a_report_needs_no_running_app() {
        report_for("all", DeviceId([7; 32]))(ReportWhy::Bad, &PlayFigures::default());
    }
}
