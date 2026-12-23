// SPDX-License-Identifier: GPL-3.0-or-later
//! `notify-when`: a timer on the phone while a process runs, and an alert when it ends.

use std::{path::PathBuf, time::Duration};

use crate::args::Cli;
use crate::targets::{resolve, wait_until_online};
use crate::{linux_watch, start_node};
use anyhow::{Context, Result, bail};
use g7link_core::{DeviceId, DeviceKind, LinkState, Node, TaskNotify};

fn now_unix_ms() -> i64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_millis() as i64)
}

fn default_command_title(first_token: &str) -> String {
    std::path::Path::new(first_token)
        .file_name()
        .and_then(|s| s.to_str())
        .filter(|s| !s.is_empty())
        .unwrap_or(first_token)
        .to_owned()
}

enum TaskTransport {
    DesktopDir(PathBuf),
    Standalone { node: Node, targets: Vec<DeviceId> },
}

impl TaskTransport {
    async fn send(&self, device_query: Option<&str>, task: &TaskNotify) -> Result<()> {
        // Only the desktop app's queue picks the phone by name here.
        match self {
            TaskTransport::DesktopDir(dir) => linux_watch::queue_desktop_task_notify(dir, device_query, task),
            TaskTransport::Standalone { node, targets } => {
                let mut sent_any = false;
                let mut last_err = None;
                for &id in targets {
                    match node.task_notify(Some(id), task.clone()).await {
                        Ok(()) => sent_any = true,
                        Err(e) => last_err = Some(e),
                    }
                }
                if !sent_any && let Some(e) = last_err {
                    bail!("couldn't notify phone: {e}");
                }
                Ok(())
            }
        }
    }

    async fn shutdown(self) {
        match self {
            TaskTransport::Standalone { node, .. } => node.shutdown().await,
            TaskTransport::DesktopDir(_) => {}
        }
    }
}

async fn connect_task_transport(cli: &Cli, device_query: Option<&str>) -> Result<TaskTransport> {
    let desktop_dir = match &cli.data_dir {
        Some(dir) => Some(dir.clone()),
        None => dirs::data_local_dir().map(|d| d.join("G7Link")),
    };
    if let Some(dir) = desktop_dir
        && linux_watch::is_desktop_running(&dir)
    {
        return Ok(TaskTransport::DesktopDir(dir));
    }
    let node = Box::pin(start_node(cli)).await?;
    let targets = match device_query {
        Some(q) => {
            let id = resolve(&node, q)?;
            wait_until_online(&node, id).await?;
            vec![id]
        }
        None => {
            let paired = node.paired_devices()?;
            let mut phones: Vec<DeviceId> =
                paired.iter().filter(|d| d.info.kind == DeviceKind::Phone).map(|d| d.id).collect();
            if phones.is_empty() {
                phones = paired.iter().map(|d| d.id).collect();
            }
            if phones.is_empty() {
                node.shutdown().await;
                bail!("no paired phone; run `g7link pair` first");
            }
            let mut events = node.events();
            let any_online = |node: &Node, ids: &[DeviceId]| {
                node.paired_devices()
                    .map(|ds| {
                        ds.iter().any(|d| ids.contains(&d.id) && matches!(d.link, LinkState::Online { .. }))
                    })
                    .unwrap_or(false)
            };
            let deadline = tokio::time::Instant::now() + Duration::from_secs(20);
            while !any_online(&node, &phones) {
                if tokio::time::timeout_at(deadline, events.recv()).await.is_err() {
                    node.shutdown().await;
                    bail!("the paired phone didn't come online within 20 seconds");
                }
            }
            phones
        }
    };
    Ok(TaskTransport::Standalone { node, targets })
}

pub(super) async fn run_notify_when(
    cli: &Cli,
    title_override: Option<&str>,
    device: Option<&str>,
    target: &[String],
) -> Result<i32> {
    if cli.as_phone {
        bail!("notify-when runs on the PC: omit --as-phone");
    }
    if target.is_empty() {
        bail!("specify a process ID or `-- <command> [args...]`");
    }

    let is_pid = target.len() == 1 && target[0].parse::<u32>().is_ok();
    if is_pid {
        let pid: u32 = target[0].parse()?;
        let watched = linux_watch::open_process(pid)?;
        let title = title_override
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(str::to_owned)
            .unwrap_or_else(|| watched.name.clone());
        let started = watched.started_epoch_ms;
        let initial_elapsed = (now_unix_ms().max(0) as u64).saturating_sub(started);
        let task_id = format!("pid-{pid}-{started}");
        let transport = connect_task_transport(cli, device).await?;
        let running = TaskNotify {
            id: task_id.clone(),
            title: title.clone(),
            active: true,
            elapsed_ms: initial_elapsed,
            exit_code: None,
        };
        transport.send(device, &running).await?;
        let mut wait_handle = tokio::task::spawn_blocking(move || linux_watch::wait_process(watched));
        let elapsed = tokio::select! {
            res = &mut wait_handle => res.context("process watch task panicked")?,
            _ = tokio::signal::ctrl_c() => {
                let dismissed = TaskNotify {
                    id: task_id,
                    title,
                    active: false,
                    elapsed_ms: 0,
                    exit_code: None,
                };
                let _ = transport.send(device, &dismissed).await;
                transport.shutdown().await;
                return Ok(130);
            }
        };
        let total_elapsed = elapsed.as_millis() as u64;
        let finished = TaskNotify {
            id: task_id,
            title: title.clone(),
            active: false,
            elapsed_ms: total_elapsed,
            exit_code: Some(0),
        };
        let took = TaskNotify::format_took(total_elapsed);
        let send_res = transport.send(device, &finished).await;
        transport.shutdown().await;
        send_res?;
        println!("{title} finished ({took}).");
        return Ok(0);
    }

    let title = title_override
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_owned)
        .unwrap_or_else(|| default_command_title(&target[0]));
    let started = now_unix_ms();
    let started_instant = std::time::Instant::now();
    let task_id = format!("cmd-{}-{started}", std::process::id());
    let mut child = tokio::process::Command::new(&target[0])
        .args(&target[1..])
        .stdin(std::process::Stdio::inherit())
        .stdout(std::process::Stdio::inherit())
        .stderr(std::process::Stdio::inherit())
        .spawn()
        .with_context(|| format!("can't start {:?}", target[0]))?;

    let transport = connect_task_transport(cli, device).await?;
    let running = TaskNotify {
        id: task_id.clone(),
        title: title.clone(),
        active: true,
        elapsed_ms: started_instant.elapsed().as_millis() as u64,
        exit_code: None,
    };
    let _ = transport.send(device, &running).await;

    let status = tokio::select! {
        res = child.wait() => res.context("failed while waiting for command")?,
        _ = tokio::signal::ctrl_c() => {
            let _ = child.kill().await;
            let dismissed = TaskNotify {
                id: task_id,
                title,
                active: false,
                elapsed_ms: 0,
                exit_code: None,
            };
            let _ = transport.send(device, &dismissed).await;
            transport.shutdown().await;
            return Ok(130);
        }
    };
    let elapsed_ms = started_instant.elapsed().as_millis() as u64;
    let exit_code = status.code().unwrap_or(1);
    let finished = TaskNotify { id: task_id, title, active: false, elapsed_ms, exit_code: Some(exit_code) };
    let send_res = transport.send(device, &finished).await;
    transport.shutdown().await;
    send_res?;
    Ok(exit_code)
}
