//! Demo mode: the dep-check window with services that make no request and answer every check
//! with a canned report for packages with made-up names, for recordings. Built only with the
//! `demo` feature; the shipped `dep-check-gui` never contains it.

use crate::TOOL;
use crate::services::{Services, post_check};
use crate::state::DepCheckState;
use chrono::Utc;
use dep_check_core::advisory::{AdvisoryKind, Severity, SourceName};
use dep_check_core::engine::CheckRequest;
use dep_check_core::report::{
    Attestations, Finding, Outcome, PackageReport, PackageStatus, REPORT_VERSION, Report,
    SourceReport, SourceStatus, Summary, SupplyChain, VersionFrom,
};
use rune::AppHandle;
use std::collections::BTreeMap;
use std::time::Duration;
use tokio::runtime::Handle;

/// How long a demo check takes before its report arrives.
const CHECK_DELAY: Duration = Duration::from_millis(1200);

/// Services that make no request: each check is answered, after a short wait, with
/// [`demo_report`].
pub struct DemoServices {
    handle: AppHandle<DepCheckState>,
    rt: Handle,
}

impl DemoServices {
    /// Services posting to `handle` and waiting on `rt`.
    pub fn new(handle: AppHandle<DepCheckState>, rt: Handle) -> Self {
        Self { handle, rt }
    }
}

impl Services for DemoServices {
    fn check(&self, request: CheckRequest) {
        post_check(&self.handle, &self.rt, async move {
            tokio::time::sleep(CHECK_DELAY).await;
            demo_report(&request)
        });
    }
}

/// The canned report for `request`'s ecosystem and offline use: three packages with made-up
/// names, so it says nothing about a real package. `example-http@0.3.1` has one demo advisory,
/// `example-json` is clean at its latest version, and `left-padd` is not found; every source
/// answered.
pub fn demo_report(request: &CheckRequest) -> Report {
    let packages = vec![
        PackageReport {
            input: "example-http@0.3.1".to_owned(),
            name: "example-http".to_owned(),
            version: Some("0.3.1".to_owned()),
            version_from: None,
            status: PackageStatus::Vulnerable,
            reason: None,
            findings: vec![demo_finding()],
            supply_chain: Some(supply_chain("MIT")),
            answers: BTreeMap::new(),
        },
        PackageReport {
            input: "example-json".to_owned(),
            name: "example-json".to_owned(),
            version: Some("2.4.0".to_owned()),
            version_from: Some(VersionFrom::DepsDevLatest),
            status: PackageStatus::Clean,
            reason: None,
            findings: Vec::new(),
            supply_chain: Some(supply_chain("MIT OR Apache-2.0")),
            answers: BTreeMap::new(),
        },
        PackageReport {
            input: "left-padd".to_owned(),
            name: "left-padd".to_owned(),
            version: None,
            version_from: None,
            status: PackageStatus::NotFound,
            reason: None,
            findings: Vec::new(),
            supply_chain: None,
            answers: BTreeMap::new(),
        },
    ];
    let statuses: Vec<PackageStatus> = packages.iter().map(|package| package.status).collect();
    Report {
        report_version: REPORT_VERSION,
        tool: TOOL.to_owned(),
        checked_at: Utc::now(),
        ecosystem: request.ecosystem,
        offline: request.offline,
        outcome: Outcome::from_statuses(&statuses),
        summary: Summary::of(&packages),
        sources: [SourceName::Osv, SourceName::DepsDev, SourceName::GitHub]
            .map(answered)
            .to_vec(),
        packages,
    }
}

/// The demo advisory: a made-up id, no alias or link, and a summary that says it is demo data.
fn demo_finding() -> Finding {
    Finding {
        id: "DEMO-2026-0001".to_owned(),
        aliases: Vec::new(),
        kind: AdvisoryKind::Vulnerability,
        severity: Severity::High,
        summary: Some(
            "Demo advisory: a request body larger than its limit is read whole".to_owned(),
        ),
        cvss: Vec::new(),
        epss: None,
        fixed_in: vec!["0.3.2".to_owned()],
        urls: Vec::new(),
        sources: vec![SourceName::Osv],
    }
}

fn supply_chain(license: &str) -> SupplyChain {
    SupplyChain {
        latest: true,
        deprecated: None,
        licenses: vec![license.to_owned()],
        published_at: None,
        source_repo: None,
        scorecard: None,
        attestations: Attestations {
            total: 0,
            verified: 0,
        },
    }
}

fn answered(source: SourceName) -> SourceReport {
    SourceReport {
        source,
        status: SourceStatus::Answered {
            blocked_until: None,
        },
        requests: 1,
        failures: Vec::new(),
        details_missing: 0,
        data_as_of: None,
    }
}
