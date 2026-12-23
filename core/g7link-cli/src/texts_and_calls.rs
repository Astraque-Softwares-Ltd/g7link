// SPDX-License-Identifier: GPL-3.0-or-later
//! A paired phone's texts, calls and contacts.

use crate::action_args::{CallArg, SmsArg};
use crate::args::{Cli, Command};
use crate::events::{clock, watch};
use crate::targets::{resolve, wait_until_online};
use crate::{node_power, with_base_caps};
use anyhow::{Context, Result};
use g7link_core::{Node, NodeEvent, SmsAttachment};

pub(super) async fn run_texts_and_calls(cli: &Cli, node: &Node) -> Result<()> {
    match &cli.command {
        Command::Sms { device, action } => {
            let mut offers = cli.offers.clone();
            offers.push(g7link_core::SMS_SHOW.into());
            node.update_power(node_power(cli), with_base_caps(offers)).await;
            let id = resolve(node, device)?;
            wait_until_online(node, id).await?;
            match action {
                SmsArg::Threads { limit } => {
                    for t in node.sms_threads(id, *limit).await.context("can't list conversations")? {
                        let who: Vec<String> = t
                            .addresses
                            .iter()
                            .zip(t.names.iter().map(Some).chain(std::iter::repeat(None)))
                            .map(|(a, n)| match n.filter(|n| !n.is_empty()) {
                                Some(n) => format!("{n} ({a})"),
                                None => a.clone(),
                            })
                            .collect();
                        println!(
                            "[{}] {}{}: {}{}",
                            t.id,
                            who.join(", "),
                            if t.unread > 0 { format!(" · {} unread", t.unread) } else { String::new() },
                            t.snippet,
                            if t.photo.is_some() { " (photo)" } else { "" }
                        );
                    }
                }
                SmsArg::Show { thread, limit } => {
                    let mut messages =
                        node.sms_messages(id, thread.clone(), None, *limit).await.context("can't read it")?;
                    messages.reverse();
                    for m in messages {
                        println!(
                            "{} {}: {}{}{}",
                            if m.outgoing { "→" } else { "←" },
                            m.address,
                            m.body,
                            m.parts.iter().map(|p| format!(" [{} {}]", p.mime, p.id)).collect::<String>(),
                            m.status.map(|s| format!(" ({s})")).unwrap_or_default()
                        );
                    }
                }
                SmsArg::Send { to, body, images } => {
                    if images.is_empty() {
                        node.sms_send(id, vec![to.clone()], body.clone()).await.context("not sent")?;
                    } else {
                        let mut attachments = Vec::with_capacity(images.len());
                        for path in images {
                            let data = std::fs::read(path)
                                .with_context(|| format!("can't read {}", path.display()))?;
                            let is_png = data.starts_with(b"\x89PNG\r\n\x1a\n")
                                || path
                                    .extension()
                                    .and_then(|e| e.to_str())
                                    .is_some_and(|e| e.eq_ignore_ascii_case("png"));
                            let mime = if is_png { "image/png" } else { "image/jpeg" }.to_owned();
                            attachments.push(SmsAttachment { mime, data });
                        }
                        node.send_sms_with_attachments(id, vec![to.clone()], body.clone(), attachments)
                            .await
                            .context("not sent")?;
                    }
                    println!("Sent.");
                }
            }
        }
        Command::Call { device, number, limit } => {
            let mut offers = cli.offers.clone();
            offers.push(g7link_core::CALLS_SHOW.into());
            node.update_power(node_power(cli), with_base_caps(offers)).await;
            let id = resolve(node, device)?;
            wait_until_online(node, id).await?;
            match number {
                Some(number) => {
                    node.call_dial(id, number.clone(), None).await.context("couldn't start the call")?;
                    println!("Calling {number}…");
                }
                None => {
                    for e in node.call_log(id, None, *limit).await.context("can't read recent calls")? {
                        let arrow = match e.direction.as_str() {
                            "incoming" => "↙",
                            "outgoing" => "↗",
                            "missed" => "✕",
                            "rejected" => "⊘",
                            _ => "•",
                        };
                        let who = match &e.name {
                            Some(n) if !n.is_empty() => format!("{n} ({})", e.number),
                            _ => e.number.clone(),
                        };
                        let dur = if e.duration > 0 {
                            format!(" · {}", clock(u64::from(e.duration) * 1000))
                        } else {
                            String::new()
                        };
                        println!(
                            "{arrow} {} {who}{dur}{}",
                            e.direction,
                            if e.photo.is_some() { " (photo)" } else { "" }
                        );
                    }
                    match node.call_sims(id).await {
                        Ok(sims) if sims.sims.is_empty() => println!("SIMs: none listed"),
                        Ok(sims) => {
                            for sim in &sims.sims {
                                let default =
                                    if sims.default.as_ref() == Some(&sim.id) { " (default)" } else { "" };
                                println!("SIM: {}{default}", sim.label);
                            }
                        }
                        Err(e) => println!("SIMs: {e}"),
                    }
                }
            }
        }
        Command::Contacts { device, query, offset, limit } => {
            let mut offers = cli.offers.clone();
            offers.push(g7link_core::CONTACTS_SHOW.into());
            node.update_power(node_power(cli), with_base_caps(offers)).await;
            let id = resolve(node, device)?;
            wait_until_online(node, id).await?;
            for c in node.contacts(id, query.clone(), *offset, *limit).await.context("can't list contacts")? {
                let nums: Vec<String> = c
                    .numbers
                    .iter()
                    .map(|n| match &n.label {
                        Some(l) if !l.is_empty() => format!("{} ({l})", n.number),
                        _ => n.number.clone(),
                    })
                    .collect();
                println!(
                    "{}{} · {}{}",
                    if c.starred { "★ " } else { "  " },
                    c.name,
                    nums.join(", "),
                    if c.photo.is_some() { " (photo)" } else { "" }
                );
            }
        }
        Command::Calls { auto, script } => {
            let mut offers = cli.offers.clone();
            offers.push(g7link_core::CALLS_SHOW.into());
            node.update_power(node_power(cli), with_base_caps(offers)).await;
            let command = auto.map(|a| match a {
                CallArg::Answer => g7link_core::CallCommand::Answer,
                CallArg::Decline => g7link_core::CallCommand::Decline,
                CallArg::Silence => g7link_core::CallCommand::Silence,
            });
            let mut events = node.events();
            let answerer = node.clone();
            let mut script = script.clone();
            tokio::spawn(async move {
                while let Ok(event) = events.recv().await {
                    if let (Some(steps), NodeEvent::Call { device, call }) = (script.as_ref(), &event)
                        && call.state == "ringing"
                        && call.incoming
                    {
                        use g7link_core::CallCommand as C;
                        for step in steps.split(',').map(str::trim) {
                            let command = match step {
                                "answer" => C::Answer,
                                "decline" | "end" => C::Decline,
                                "silence" => C::Silence,
                                "mute" => C::Mute(true),
                                "unmute" => C::Mute(false),
                                "speaker" => C::Speaker(true),
                                "earpiece" => C::Speaker(false),
                                "hold" => C::Hold(true),
                                "unhold" => C::Hold(false),
                                "up" => C::Volume(true),
                                "down" => C::Volume(false),
                                s if s.starts_with("wait:") => {
                                    let secs = s[5..].parse().unwrap_or(1);
                                    tokio::time::sleep(std::time::Duration::from_secs(secs)).await;
                                    continue;
                                }
                                s if s.len() == 1 => C::Dtmf(s.chars().next().unwrap_or('0')),
                                other => {
                                    println!("Unknown step {other}");
                                    continue;
                                }
                            };
                            match answerer.call_command(*device, call.id.clone(), command).await {
                                Ok(()) => println!("Did it: {command:?}."),
                                Err(e) => println!("Couldn't {command:?}: {e}"),
                            }
                        }
                        script = None;
                    }
                    if let (Some(command), NodeEvent::Call { device, call }) = (command, &event)
                        && call.state == "ringing"
                        && call.incoming
                    {
                        // Long enough to see it ring.
                        tokio::time::sleep(std::time::Duration::from_secs(3)).await;
                        match answerer.call_command(*device, call.id.clone(), command).await {
                            Ok(()) => println!("Did it: {command:?}."),
                            Err(e) => println!("Couldn't {command:?}: {e}"),
                        }
                    }
                }
            });
            watch(node, false).await?;
        }
        _ => unreachable!("handled in run"),
    }
    Ok(())
}
