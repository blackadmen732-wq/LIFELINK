//! leap-sim: run every routing policy on the same scenarios and seeds.
//!
//! ```text
//! leap-sim [--quick] [--seeds N] [--only NAME] [--scale N] [--out DIR]
//! ```

use std::fmt::Write as _;
use std::path::PathBuf;

use leap_simulator::{run, summarize, PolicyKind, Scenario, Summary};

fn main() {
    let args: Vec<String> = std::env::args().collect();
    let flag = |f: &str| {
        args.iter()
            .position(|a| a == f)
            .and_then(|i| args.get(i + 1))
            .cloned()
    };
    let quick = args.iter().any(|a| a == "--quick");
    let seeds: u64 = flag("--seeds")
        .and_then(|s| s.parse().ok())
        .unwrap_or(if quick { 1 } else { 3 });
    let out = PathBuf::from(flag("--out").unwrap_or_else(|| "results".into()));
    let mut scenarios = vec![
        Scenario::festival(),
        Scenario::concert(),
        Scenario::sparse(),
        Scenario::festival_gateways(),
    ];
    if let Some(n) = flag("--scale").and_then(|s| s.parse().ok()) {
        scenarios.push(Scenario::scale(n));
    }
    if let Some(only) = flag("--only") {
        scenarios.retain(|s| s.name == only);
    }
    if quick {
        for s in &mut scenarios {
            s.duration_s /= 4;
            s.traffic_stop_before_end_s /= 4;
            s.text_ttl_s /= 4.0;
            s.photo_ttl_s /= 4.0;
        }
    }
    std::fs::create_dir_all(&out).expect("create output dir");
    let mut all: Vec<(Scenario, Vec<Summary>)> = Vec::new();
    for sc in scenarios {
        let policies: Vec<PolicyKind> = if sc.gateway_share > 0.0 {
            vec![
                PolicyKind::Prophet,
                PolicyKind::LeapHeuristic,
                PolicyKind::LeapCost,
            ]
        } else {
            PolicyKind::ALL.to_vec()
        };
        eprintln!(
            "scenario {} ({} phones, {} s, {} seeds)",
            sc.name, sc.nodes, sc.duration_s, seeds
        );
        let summaries: Vec<Summary> = std::thread::scope(|s| {
            let handles: Vec<_> = policies
                .iter()
                .map(|k| {
                    let sc = &sc;
                    s.spawn(move || {
                        let runs: Vec<_> = (1..=seeds).map(|seed| run(sc, *k, seed)).collect();
                        summarize(&sc.name, runs)
                    })
                })
                .collect();
            handles
                .into_iter()
                .map(|h| h.join().expect("simulation thread"))
                .collect()
        });
        for s in &summaries {
            eprintln!(
                "  {:<22} text {:>5.1}%  median {:>6.2}s  p95 {:>7.1}s  live-path {:>4.1}% of which <1s {:>5.1}%  tx/deliv {:>7.1}  ({} ms/run)",
                s.policy,
                s.text_delivery_ratio.0 * 100.0,
                s.text_latency_median_s.0,
                s.text_latency_p95_s.0,
                s.text_live_path_share.0 * 100.0,
                s.live_path_texts_under_1s.0 * 100.0,
                s.transmissions_per_delivered.0,
                s.runs.iter().map(|r| r.runtime_ms).sum::<u128>() / s.runs.len() as u128
            );
        }
        all.push((sc, summaries));
    }
    let json = serde_json::to_string_pretty(
        &all.iter()
            .map(|(sc, s)| serde_json::json!({"scenario": sc, "results": s}))
            .collect::<Vec<_>>(),
    )
    .expect("serialize");
    std::fs::write(out.join("sim-results.json"), json).expect("write json");
    std::fs::write(out.join("sim-results.md"), markdown(&all)).expect("write md");
    eprintln!("wrote {}", out.display());
}

fn pct(x: (f64, f64)) -> String {
    if x.0.is_nan() {
        "–".into()
    } else {
        format!("{:.1}% ± {:.1}", x.0 * 100.0, x.1 * 100.0)
    }
}
fn secs(x: (f64, f64)) -> String {
    if x.0.is_nan() {
        "–".into()
    } else if x.0 < 10.0 {
        format!("{:.2} s", x.0)
    } else {
        format!("{:.0} s", x.0)
    }
}
fn num(x: (f64, f64)) -> String {
    if x.0.is_nan() {
        "–".into()
    } else if x.0 >= 10_000.0 {
        format!("{:.0} k", x.0 / 1000.0)
    } else {
        format!("{:.1}", x.0)
    }
}

fn markdown(all: &[(Scenario, Vec<Summary>)]) -> String {
    let mut s = String::new();
    for (sc, rows) in all {
        let _ = writeln!(
            s,
            "### {} — {} phones, {:.0} m × {:.0} m, range {} m, {} min, {} seed(s)\n",
            sc.name,
            sc.nodes,
            sc.width_m,
            sc.height_m,
            sc.range_m,
            sc.duration_s / 60,
            rows[0].seeds
        );
        let _ = writeln!(
            s,
            "Texts whose recipient had a live path (≤ {} hops) when sent: {}.\n",
            sc.rounds,
            pct(rows[0].text_live_path_share)
        );
        let _ = writeln!(s, "| Policy | Text delivered | Text median | Text p95 | Texts < 1 s | Live-path texts < 1 s | Photo preview | Photo complete | Transmissions / delivered | Bytes / delivered | Buffer drops | Relay bytes on low-battery phones |");
        let _ = writeln!(s, "|---|---|---|---|---|---|---|---|---|---|---|---|");
        for r in rows {
            let photo = |x| {
                if sc.photo_interval_s > 0.0 {
                    pct(x)
                } else {
                    "–".into()
                }
            };
            let _ = writeln!(
                s,
                "| {} | {} | {} | {} | {} | {} | {} | {} | {} | {} | {} | {} |",
                r.policy,
                pct(r.text_delivery_ratio),
                secs(r.text_latency_median_s),
                secs(r.text_latency_p95_s),
                pct(r.text_under_1s_share),
                pct(r.live_path_texts_under_1s),
                photo(r.photo_preview_ratio),
                photo(r.photo_complete_ratio),
                num(r.transmissions_per_delivered),
                num(r.bytes_per_delivered),
                num(r.buffer_drops),
                num(r.low_battery_relay_bytes),
            );
        }
        let _ = writeln!(s);
    }
    s
}
