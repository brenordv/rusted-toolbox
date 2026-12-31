use crate::cli_utils::supplemental_header;
use crate::models::{IpMode, OutputMode, PacketResult, PingxArgs, ResolvedTargetInfo};
use anyhow::Result;
use chrono::Timelike;
use common_capture::cancel::flag_set;
use common_cli::broken_pipe::{write_line, write_out};
use common_cli::stream_run::{Interrupted, RunOutcome, check_shutdown, finish_run};
use common_utils::string_utils::escape_for_terminal_display;
use dns_lookup::lookup_addr;
use serde::Serialize;
use std::io::Write;
use std::net::IpAddr;
use std::sync::atomic::{AtomicBool, Ordering};
use surge_ping::{Client, ConfigBuilder, ICMP, PingIdentifier, PingSequence};
use tokio::time::{Duration, Instant, sleep};
use tracing::debug;

#[derive(Serialize)]
struct JsonOutput<'a> {
    host: &'a str,
    ip: String,
    reverse_dns: Option<&'a str>,
    size: usize,
    sent: u64,
    received: u64,
    loss_percent: f64,
    packets: Vec<PacketLine>,
}

#[derive(Serialize)]
struct PacketLine {
    icmp_seq: u16,
    time: f64,
}

pub async fn resolve_target(args: &PingxArgs) -> Result<ResolvedTargetInfo> {
    let host = args.target.clone();

    let ip: IpAddr = loop {
        let mut addrs: Vec<IpAddr> = Vec::new();
        let mut last_err: Option<String> = None;

        match tokio::net::lookup_host((host.as_str(), 0)).await {
            Ok(iter) => {
                for s in iter {
                    let ip = s.ip();
                    match args.ip_mode {
                        IpMode::Auto => addrs.push(ip),
                        IpMode::V4 => {
                            if ip.is_ipv4() {
                                addrs.push(ip)
                            }
                        }
                        IpMode::V6 => {
                            if ip.is_ipv6() {
                                addrs.push(ip)
                            }
                        }
                    }
                }
            }
            Err(e) => {
                last_err = Some(format!("DNS resolution failed: {}", e));
            }
        }

        // Fallback: direct parse
        if addrs.is_empty() {
            if let Ok(ip) = host.parse::<IpAddr>() {
                let is_ok = match args.ip_mode {
                    IpMode::Auto => true,
                    IpMode::V4 => ip.is_ipv4(),
                    IpMode::V6 => ip.is_ipv6(),
                };
                if is_ok {
                    addrs.push(ip);
                }
            } else if last_err.is_none() {
                last_err = Some("Failed to parse host as IP address".to_string());
            }
        }

        if let Some(first) = addrs.first().copied() {
            break first;
        }

        // No address resolved; decide whether to stop or keep trying
        if args.stop_on_error {
            let msg = last_err.unwrap_or_else(|| "Failed to resolve target".to_string());
            return Err(anyhow::anyhow!(msg));
        } else {
            if !args.quiet {
                if let Some(msg) = &last_err {
                    eprintln!("resolve error for '{}': {}", host, msg);
                } else {
                    eprintln!("resolve error for '{}': no addresses found", host);
                }
            }
            // simple retry delay
            sleep(Duration::from_secs(1)).await;
        }
    };

    // lookup_addr wraps the synchronous getnameinfo call, so it runs on
    // tokio's blocking pool instead of stalling the async runtime. PTR
    // records are attacker-controlled and the name flows into terminal
    // output, CSV, and templates, so control and bidi-control characters
    // are escaped.
    let reverse_dns = if args.numeric {
        None
    } else {
        match tokio::task::spawn_blocking(move || lookup_addr(&ip).ok()).await {
            Ok(name) => name.map(|n| escape_for_terminal_display(&n)),
            Err(e) => {
                // An ordinary lookup failure stays silent (None), but a
                // panicked lookup task is a defect signal worth a trace.
                debug!(error = %e, "reverse-DNS lookup task failed");
                None
            }
        }
    };

    Ok(ResolvedTargetInfo {
        host,
        ip,
        reverse_dns,
    })
}

/// The Resolved Target block belongs to human-readable default output only:
/// `--quiet` asks for silence, and the json/csv/template modes feed parsers
/// that a leading header block would break.
fn should_print_supplemental(args: &PingxArgs) -> bool {
    !args.quiet && matches!(args.output, OutputMode::Default)
}

/// Pings the target and writes the results to `out`. A closed output pipe ends the run early, as
/// does Ctrl+C. After the first packet, Ctrl+C still writes the final statistics, except in template
/// mode, which has none.
///
/// # Errors
/// Fails when the target cannot be resolved, when no ping socket can be opened, or when `out`
/// fails for a reason other than a closed pipe.
pub async fn run_ping(
    args: &PingxArgs,
    shutdown: &AtomicBool,
    out: &mut impl Write,
) -> Result<RunOutcome> {
    let result = ping_target(args, shutdown, out).await;
    Ok(finish_run(result.map(|()| true), shutdown, out)?.outcome)
}

/// Waits for `work`, or fails with the [`Interrupted`] marker as soon as Ctrl+C is seen.
async fn until_shutdown<T>(
    shutdown: &AtomicBool,
    work: impl Future<Output = Result<T>>,
) -> Result<T> {
    tokio::select! {
        biased;
        () = flag_set(shutdown) => Err(Interrupted.into()),
        result = work => result,
    }
}

async fn ping_target(args: &PingxArgs, shutdown: &AtomicBool, out: &mut impl Write) -> Result<()> {
    let resolved = until_shutdown(shutdown, resolve_target(args)).await?;
    write_preamble(args, &resolved, out)?;

    let mut config_builder = ConfigBuilder::default();

    let icmp = if resolved.ip.is_ipv4() {
        ICMP::V4
    } else {
        ICMP::V6
    };

    config_builder = config_builder.kind(icmp);

    let config = config_builder.build();

    let client = Client::new(&config)?;
    let identifier = PingIdentifier(rand_identifier());
    let timeout = Duration::from_secs_f64(args.per_reply_timeout_secs);
    let payload = vec![0u8; args.payload_size_bytes];

    ping_loop(args, &resolved, shutdown, out, async |wire_seq| {
        let mut pinger = client.pinger(resolved.ip, identifier).await;
        pinger.timeout(timeout);
        let (_packet, round_trip) = pinger.ping(PingSequence(wire_seq), &payload).await?;
        Ok(round_trip)
    })
    .await
}

/// Writes what comes before the first packet: the Resolved Target block, the verbose lines, and
/// the CSV header, each only when the arguments ask for it.
fn write_preamble(
    args: &PingxArgs,
    resolved: &ResolvedTargetInfo,
    out: &mut impl Write,
) -> Result<()> {
    if should_print_supplemental(args) {
        write_line(out, &supplemental_header(args, resolved))?;
    }

    if args.verbose && !args.quiet {
        write_line(out, &format!("[verbose] target: {}", args.target))?;
        write_line(out, &format!("[verbose] resolved ip: {}", resolved.ip))?;
        let reverse_dns = resolved.reverse_dns.as_deref().unwrap_or("(none)");
        write_line(out, &format!("[verbose] reverse dns: {reverse_dns}"))?;
        write_line(
            out,
            &format!(
                "[verbose] ip mode: {:?}, payload: {} bytes",
                args.ip_mode, args.payload_size_bytes
            ),
        )?;
    }

    if matches!(args.output, OutputMode::Csv) && !args.quiet {
        let timestamp = if args.timestamp_prefix {
            "timestamp,"
        } else {
            ""
        };
        write_line(
            out,
            &format!("{timestamp}host,ip,reverse_dns,size,icmp_seq,time"),
        )?;
    }

    Ok(())
}

/// Sends packets with `ping`, which returns the round-trip time of one sequence number, and
/// writes one line for each. The loop ends at the packet count, the deadline, the first loss
/// when the arguments say so, or Ctrl+C. The final statistics follow in each case, except in template mode.
///
/// # Errors
/// Fails with the [`Interrupted`] marker when the shutdown flag is set at the end, and when `out`
/// fails.
async fn ping_loop(
    args: &PingxArgs,
    resolved: &ResolvedTargetInfo,
    shutdown: &AtomicBool,
    out: &mut impl Write,
    mut ping: impl AsyncFnMut(u16) -> Result<Duration>,
) -> Result<()> {
    let mut sequence: u64 = 0;
    let deadline_start = Instant::now();
    let mut sent: u64 = 0;
    let mut received: u64 = 0;
    let mut lines_for_json: Vec<PacketLine> = Vec::new();

    // stats timer
    let mut next_stats_due = args
        .stats_every_secs
        .map(|e| Instant::now() + Duration::from_secs_f64(e));

    loop {
        if let Some(deadline) = args.overall_deadline_secs
            && deadline_start.elapsed() >= Duration::from_secs_f64(deadline)
        {
            break;
        }

        if shutdown.load(Ordering::Relaxed) {
            break;
        }

        sequence += 1;
        sent += 1;
        // The ICMP sequence field is 16 bits; every output reports this wrapped
        // value so displayed and on-wire sequences stay identical past 65535.
        let wire_seq = sequence as u16;

        let mut had_error = false;
        match ping(wire_seq).await {
            Ok(round_trip) => {
                received += 1;
                let time_ms = round_trip.as_secs_f64() * 1000.0;
                let packet_res = PacketResult {
                    icmp_seq: wire_seq,
                    time_ms,
                    error: None,
                };
                write_packet_line(out, args, resolved, &packet_res)?;
                if matches!(args.output, OutputMode::Json) {
                    lines_for_json.push(PacketLine {
                        icmp_seq: wire_seq,
                        time: time_ms,
                    });
                }
            }
            Err(e) => {
                had_error = true;
                let packet_res = PacketResult {
                    icmp_seq: wire_seq,
                    time_ms: 0.0,
                    error: Some(e.to_string()),
                };
                write_packet_line(out, args, resolved, &packet_res)?;
                if args.beep_on_loss {
                    write_out(out, b"\x07")?;
                }
            }
        }
        if had_error && args.stop_on_error {
            break;
        }

        if let Some(every) = args.stats_every_secs
            && let Some(due) = next_stats_due
            && Instant::now() >= due
        {
            write_stats(out, args, sent, received)?;
            next_stats_due = Some(due + Duration::from_secs_f64(every));
        }

        // The interval spaces packets; after the final one there is nothing
        // left to space, so the summary prints immediately.
        if !args.is_infinite() && sent >= args.count as u64 {
            break;
        }

        sleep(Duration::from_secs_f64(args.interval_secs)).await;
    }

    // Final stats
    if matches!(args.output, OutputMode::Default | OutputMode::Csv) {
        write_stats(out, args, sent, received)?;
    }

    if matches!(args.output, OutputMode::Json) {
        let loss = loss_percent(sent, received);
        let json = JsonOutput {
            host: &resolved.host,
            ip: resolved.ip.to_string(),
            reverse_dns: resolved.reverse_dns.as_deref(),
            size: args.payload_size_bytes + 8,
            sent,
            received,
            loss_percent: loss,
            packets: lines_for_json,
        };
        write_line(out, &serde_json::to_string_pretty(&json)?)?;
    }

    check_shutdown(shutdown)
}

/// Packet-loss percentage; 0 sent counts as 0% loss (never NaN).
fn loss_percent(sent: u64, received: u64) -> f64 {
    if sent == 0 {
        return 0.0;
    }
    ((sent - received) as f64) * 100.0 / (sent as f64)
}

/// Replaces every case-insensitive, non-overlapping occurrence of
/// `needle_lower` (already lowercase) left to right. An empty needle returns
/// the input unchanged.
fn replace_ci(s: String, needle_lower: &str, replacement: &str) -> String {
    if needle_lower.is_empty() {
        return s;
    }
    let mut out = String::with_capacity(s.len());
    let mut i = 0usize;
    let lower = s.to_ascii_lowercase();
    while let Some(pos) = lower[i..].find(needle_lower) {
        let abs = i + pos;
        out.push_str(&s[i..abs]);
        out.push_str(replacement);
        i = abs + needle_lower.len();
    }
    out.push_str(&s[i..]);
    out
}

/// Renders one packet line from a custom template: substitutes every known tag
/// case-insensitively and, when `timestamp_prefix` is set, prepends `timestamp`
/// unless the template already contains a %timestamp% tag. Unknown tags pass
/// through unchanged.
fn render_template_line(
    template: &str,
    resolved: &ResolvedTargetInfo,
    res: &PacketResult,
    payload_size_bytes: usize,
    timestamp_prefix: bool,
    timestamp: &str,
) -> String {
    let prefix_with_timestamp =
        timestamp_prefix && !template.to_ascii_lowercase().contains("%timestamp%");
    let ip_str = resolved.ip.to_string();
    let header_size = if resolved.ip.is_ipv4() {
        20 + 8
    } else {
        40 + 8
    };
    let mut out = template.to_string();
    let kv = [
        ("%host%", resolved.host.as_str()),
        ("%ip%", ip_str.as_str()),
        (
            "%reverse_dns%",
            resolved.reverse_dns.as_deref().unwrap_or(""),
        ),
        ("%icmp_seq%", &res.icmp_seq.to_string()),
        ("%time%", &format!("{:.2}", res.time_ms)),
        ("%timestamp%", timestamp),
        ("%size%", &(payload_size_bytes + header_size).to_string()),
        ("%size_no_headers%", &payload_size_bytes.to_string()),
        ("%error%", res.error.as_deref().unwrap_or("")),
    ];
    for (tag, val) in kv.iter() {
        out = replace_ci(out, tag.to_ascii_lowercase().as_str(), val);
    }
    if prefix_with_timestamp {
        format!("{} {}", timestamp, out)
    } else {
        out
    }
}

fn write_packet_line(
    out: &mut impl Write,
    args: &PingxArgs,
    resolved: &ResolvedTargetInfo,
    res: &PacketResult,
) -> Result<()> {
    if args.quiet {
        return Ok(());
    }
    let ip_str = resolved.ip.to_string();
    let ts_val = chrono::Utc::now().to_rfc3339();
    let ts = if args.timestamp_prefix {
        format!("{} ", ts_val)
    } else {
        String::new()
    };
    let line = match &args.output {
        OutputMode::Default => {
            if let Some(err) = &res.error {
                format!("{}error: {}", ts, err)
            } else {
                let from_name = if !args.numeric {
                    resolved.reverse_dns.as_deref().unwrap_or(&resolved.host)
                } else {
                    &resolved.host
                };
                format!(
                    "{}{} bytes from {} ({}): icmp_seq={} time={:.2} ms",
                    ts,
                    args.payload_size_bytes + 8,
                    from_name,
                    ip_str,
                    res.icmp_seq,
                    res.time_ms,
                )
            }
        }
        OutputMode::Csv => {
            // [timestamp,] host,ip,reverse_dns,size,icmp_seq,time
            let rdns = resolved.reverse_dns.as_deref().unwrap_or("");
            if args.timestamp_prefix {
                format!(
                    "{},{},{},{},{},{},{:.2}",
                    ts_val,
                    resolved.host,
                    ip_str,
                    rdns,
                    args.payload_size_bytes + 8,
                    res.icmp_seq,
                    res.time_ms,
                )
            } else {
                format!(
                    "{},{},{},{},{},{:.2}",
                    resolved.host,
                    ip_str,
                    rdns,
                    args.payload_size_bytes + 8,
                    res.icmp_seq,
                    res.time_ms,
                )
            }
        }
        // Aggregated at the end.
        OutputMode::Json => return Ok(()),
        OutputMode::Template(tpl) => render_template_line(
            tpl,
            resolved,
            res,
            args.payload_size_bytes,
            args.timestamp_prefix,
            &ts_val,
        ),
    };
    write_line(out, &line)
}

fn write_stats(out: &mut impl Write, args: &PingxArgs, sent: u64, received: u64) -> Result<()> {
    let loss = loss_percent(sent, received);
    match &args.output {
        OutputMode::Default => write_line(
            out,
            &format!(
                "\n--- statistics ---\n\
                 {sent} packets transmitted, {received} received, {loss:.1}% packet loss"
            ),
        ),
        // Consistent, machine-readable stats line
        OutputMode::Csv => write_line(out, &format!("stats,{sent},{received},{loss:.1}")),
        // Suppress periodic human/template stats to avoid breaking format.
        // Final JSON includes stats; template stats are not defined yet.
        OutputMode::Json | OutputMode::Template(_) => Ok(()),
    }
}

fn rand_identifier() -> u16 {
    // Simple deterministic-ish identifier
    (std::process::id() as u16) ^ ((chrono::Utc::now().nanosecond() & 0xFFFF) as u16)
}

#[cfg(test)]
mod tests {
    use super::*;
    use common_cli::test_writers::{ClosedByInterrupt, ClosedPipe, FailingDisk};
    use std::net::{Ipv4Addr, Ipv6Addr};

    fn resolved(ip: IpAddr, reverse_dns: Option<&str>) -> ResolvedTargetInfo {
        ResolvedTargetInfo {
            host: "example.com".to_string(),
            ip,
            reverse_dns: reverse_dns.map(str::to_string),
        }
    }

    fn packet(icmp_seq: u16, time_ms: f64, error: Option<&str>) -> PacketResult {
        PacketResult {
            icmp_seq,
            time_ms,
            error: error.map(str::to_string),
        }
    }

    fn ping_args(quiet: bool, output: OutputMode) -> PingxArgs {
        PingxArgs {
            target: "example.com".to_string(),
            count: 3,
            interval_secs: 1.0,
            payload_size_bytes: 56,
            per_reply_timeout_secs: 2.0,
            overall_deadline_secs: None,
            continuous: false,
            ip_mode: IpMode::Auto,
            timestamp_prefix: false,
            quiet,
            verbose: false,
            numeric: false,
            output,
            stats_every_secs: None,
            beep_on_loss: false,
            stop_on_error: true,
        }
    }

    #[test]
    fn supplemental_header_prints_only_in_loud_default_mode() {
        assert!(should_print_supplemental(&ping_args(
            false,
            OutputMode::Default
        )));

        assert!(!should_print_supplemental(&ping_args(
            true,
            OutputMode::Default
        )));
        assert!(!should_print_supplemental(&ping_args(
            false,
            OutputMode::Json
        )));
        assert!(!should_print_supplemental(&ping_args(
            false,
            OutputMode::Csv
        )));
        assert!(!should_print_supplemental(&ping_args(
            false,
            OutputMode::Template("%host%".to_string())
        )));
    }

    /// Arguments for a target that needs no name lookup and a loop that needs no wait.
    fn fast_args(output: OutputMode) -> PingxArgs {
        PingxArgs {
            target: "127.0.0.1".to_string(),
            interval_secs: 0.0,
            numeric: true,
            ..ping_args(false, output)
        }
    }

    fn localhost() -> ResolvedTargetInfo {
        resolved(IpAddr::V4(Ipv4Addr::LOCALHOST), None)
    }

    #[tokio::test]
    async fn ctrl_c_during_the_loop_prints_the_statistics_and_interrupts() {
        let shutdown = AtomicBool::new(false);
        let mut out: Vec<u8> = Vec::new();
        let args = fast_args(OutputMode::Csv);

        let error = ping_loop(&args, &localhost(), &shutdown, &mut out, async |sequence| {
            shutdown.store(sequence == 2, Ordering::Relaxed);
            Ok(Duration::from_millis(5))
        })
        .await
        .unwrap_err();

        assert!(error.is::<Interrupted>());
        assert_eq!(
            String::from_utf8(out).unwrap(),
            "example.com,127.0.0.1,,64,1,5.00\n\
             example.com,127.0.0.1,,64,2,5.00\n\
             stats,2,2,0.0\n"
        );
    }

    #[tokio::test]
    async fn the_loop_completes_after_the_last_packet() {
        let mut out: Vec<u8> = Vec::new();
        let args = fast_args(OutputMode::Default);

        ping_loop(
            &args,
            &localhost(),
            &AtomicBool::new(false),
            &mut out,
            async |_| Ok(Duration::from_millis(5)),
        )
        .await
        .unwrap();

        let text = String::from_utf8(out).unwrap();
        assert!(
            text.starts_with("64 bytes from example.com (127.0.0.1): icmp_seq=1 time=5.00 ms\n"),
            "{text}"
        );
        assert!(
            text.ends_with(
                "\n--- statistics ---\n3 packets transmitted, 3 received, 0.0% packet loss\n"
            ),
            "{text}"
        );
    }

    #[tokio::test]
    async fn quiet_hides_the_packet_lines_and_keeps_the_periodic_statistics() {
        let mut out: Vec<u8> = Vec::new();
        let args = PingxArgs {
            quiet: true,
            stats_every_secs: Some(0.0),
            ..fast_args(OutputMode::Csv)
        };

        ping_loop(
            &args,
            &localhost(),
            &AtomicBool::new(false),
            &mut out,
            async |_| Ok(Duration::from_millis(5)),
        )
        .await
        .unwrap();

        assert_eq!(
            String::from_utf8(out).unwrap(),
            "stats,1,1,0.0\nstats,2,2,0.0\nstats,3,3,0.0\nstats,3,3,0.0\n"
        );
    }

    #[tokio::test]
    async fn a_lost_packet_is_reported_and_stops_the_loop() {
        let mut out: Vec<u8> = Vec::new();
        let args = PingxArgs {
            beep_on_loss: true,
            stop_on_error: true,
            ..fast_args(OutputMode::Default)
        };

        ping_loop(
            &args,
            &localhost(),
            &AtomicBool::new(false),
            &mut out,
            async |_| anyhow::bail!("Request timeout"),
        )
        .await
        .unwrap();

        assert_eq!(
            String::from_utf8(out).unwrap(),
            "error: Request timeout\n\x07\n--- statistics ---\n\
             1 packets transmitted, 0 received, 100.0% packet loss\n"
        );
    }

    #[tokio::test]
    async fn json_and_template_output_hold_the_packets() {
        for (output, expected) in [
            (OutputMode::Json, "\"received\": 3"),
            (OutputMode::Template("seq=%icmp_seq%".to_string()), "seq=3"),
        ] {
            let mut out: Vec<u8> = Vec::new();

            ping_loop(
                &fast_args(output),
                &localhost(),
                &AtomicBool::new(false),
                &mut out,
                async |_| Ok(Duration::from_millis(5)),
            )
            .await
            .unwrap();

            let text = String::from_utf8(out).unwrap();
            assert!(text.contains(expected), "{text}");
        }
    }

    #[tokio::test]
    async fn a_closed_pipe_completes_the_run() {
        let shutdown = AtomicBool::new(false);

        let outcome = run_ping(&fast_args(OutputMode::Csv), &shutdown, &mut ClosedPipe)
            .await
            .unwrap();

        assert_eq!(outcome, RunOutcome::Completed);
    }

    #[tokio::test]
    async fn ctrl_c_that_also_closes_the_pipe_interrupts_the_run() {
        let shutdown = AtomicBool::new(false);
        let mut out = ClosedByInterrupt(&shutdown);

        let outcome = run_ping(&fast_args(OutputMode::Default), &shutdown, &mut out)
            .await
            .unwrap();

        assert_eq!(outcome, RunOutcome::Interrupted);
    }

    #[tokio::test]
    async fn an_output_that_fails_for_another_reason_is_an_error() {
        let shutdown = AtomicBool::new(false);

        let result = run_ping(&fast_args(OutputMode::Csv), &shutdown, &mut FailingDisk).await;

        assert!(result.is_err());
    }

    #[tokio::test]
    async fn ctrl_c_during_the_name_lookup_ends_the_run_with_no_output() {
        let shutdown = AtomicBool::new(true);
        let mut out: Vec<u8> = Vec::new();

        let outcome = run_ping(&fast_args(OutputMode::Default), &shutdown, &mut out)
            .await
            .unwrap();

        assert_eq!(outcome, RunOutcome::Interrupted);
        assert!(out.is_empty(), "{}", String::from_utf8_lossy(&out));
    }

    #[tokio::test]
    async fn ctrl_c_ends_a_wait_that_has_no_end() {
        let shutdown = AtomicBool::new(false);
        let press_ctrl_c = async {
            sleep(Duration::from_millis(10)).await;
            shutdown.store(true, Ordering::Relaxed);
        };

        let (result, ()) = tokio::join!(
            until_shutdown(&shutdown, std::future::pending::<Result<()>>()),
            press_ctrl_c
        );

        assert!(result.unwrap_err().is::<Interrupted>());
    }

    #[test]
    fn the_preamble_has_the_target_block_and_the_verbose_lines() {
        let mut out: Vec<u8> = Vec::new();
        let args = PingxArgs {
            verbose: true,
            ..fast_args(OutputMode::Default)
        };

        write_preamble(&args, &localhost(), &mut out).unwrap();

        assert_eq!(
            String::from_utf8(out).unwrap(),
            format!(
                "{}\n\
                 [verbose] target: 127.0.0.1\n\
                 [verbose] resolved ip: 127.0.0.1\n\
                 [verbose] reverse dns: (none)\n\
                 [verbose] ip mode: Auto, payload: 56 bytes\n",
                supplemental_header(&args, &localhost())
            )
        );
    }

    #[test]
    fn the_csv_header_names_the_timestamp_column_only_with_timestamps() {
        for (timestamp_prefix, expected) in [
            (false, "host,ip,reverse_dns,size,icmp_seq,time\n"),
            (true, "timestamp,host,ip,reverse_dns,size,icmp_seq,time\n"),
        ] {
            let mut out: Vec<u8> = Vec::new();
            let args = PingxArgs {
                timestamp_prefix,
                ..fast_args(OutputMode::Csv)
            };

            write_preamble(&args, &localhost(), &mut out).unwrap();

            assert_eq!(String::from_utf8(out).unwrap(), expected);
        }
    }

    #[test]
    fn loss_percent_with_zero_sent_is_zero() {
        assert_eq!(loss_percent(0, 0), 0.0);
    }

    #[test]
    fn loss_percent_with_no_replies_is_one_hundred() {
        assert_eq!(loss_percent(5, 0), 100.0);
    }

    #[test]
    fn loss_percent_with_partial_replies() {
        assert_eq!(loss_percent(4, 3), 25.0);
    }

    #[test]
    fn replace_ci_replaces_case_insensitively_and_keeps_surroundings() {
        assert_eq!(
            replace_ci("Host=%HOST% host=%Host%".to_string(), "%host%", "a"),
            "Host=a host=a"
        );
    }

    #[test]
    fn replace_ci_consumes_matches_left_to_right_without_overlap() {
        assert_eq!(replace_ci("aaa".to_string(), "aa", "b"), "ba");
    }

    #[test]
    fn replace_ci_with_empty_needle_returns_input_unchanged() {
        assert_eq!(replace_ci("abc".to_string(), "", "x"), "abc");
    }

    #[test]
    fn render_template_line_substitutes_every_tag() {
        let info = resolved(IpAddr::V4(Ipv4Addr::LOCALHOST), Some("localhost"));
        let res = packet(7, 1.234, Some("boom"));
        let line = render_template_line(
            "%host% %ip% %reverse_dns% %icmp_seq% %time% %timestamp% %size% %size_no_headers% %error%",
            &info,
            &res,
            56,
            false,
            "2026-01-01T00:00:00Z",
        );
        assert_eq!(
            line,
            "example.com 127.0.0.1 localhost 7 1.23 2026-01-01T00:00:00Z 84 56 boom"
        );
    }

    #[test]
    fn render_template_line_uses_ipv6_header_sizes() {
        let info = resolved(IpAddr::V6(Ipv6Addr::LOCALHOST), None);
        let res = packet(1, 0.0, None);
        let line = render_template_line("%size%/%size_no_headers%", &info, &res, 56, false, "ts");
        assert_eq!(line, "104/56");
    }

    #[test]
    fn render_template_line_matches_tags_case_insensitively() {
        let info = resolved(IpAddr::V4(Ipv4Addr::LOCALHOST), None);
        let res = packet(3, 2.0, None);
        let line = render_template_line("%HOST% seq=%Icmp_Seq%", &info, &res, 56, false, "ts");
        assert_eq!(line, "example.com seq=3");
    }

    #[test]
    fn render_template_line_prefixes_timestamp_when_template_lacks_the_tag() {
        let info = resolved(IpAddr::V4(Ipv4Addr::LOCALHOST), None);
        let res = packet(3, 2.0, None);
        let line = render_template_line(
            "seq=%icmp_seq%",
            &info,
            &res,
            56,
            true,
            "2026-01-01T00:00:00Z",
        );
        assert_eq!(line, "2026-01-01T00:00:00Z seq=3");
    }

    #[test]
    fn render_template_line_skips_prefix_when_template_has_timestamp_tag() {
        let info = resolved(IpAddr::V4(Ipv4Addr::LOCALHOST), None);
        let res = packet(3, 2.0, None);
        let line = render_template_line(
            "%TimeStamp% seq=%icmp_seq%",
            &info,
            &res,
            56,
            true,
            "2026-01-01T00:00:00Z",
        );
        assert_eq!(line, "2026-01-01T00:00:00Z seq=3");
    }

    #[test]
    fn render_template_line_passes_unknown_tags_through() {
        let info = resolved(IpAddr::V4(Ipv4Addr::LOCALHOST), None);
        let res = packet(3, 2.0, None);
        let line = render_template_line("%host% %bogus%", &info, &res, 56, false, "ts");
        assert_eq!(line, "example.com %bogus%");
    }
}
