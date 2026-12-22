//! Everything the remote script printed, as a report. The parsers are in
//! `telepad_domain::parse`; the lines of `docker ... --format '{{json .}}'`
//! are read here.

pub use telepad_domain::parse::*;

use crate::cluster::parse_swarm;
use crate::model::HostReport;

pub fn parse_report(output: &str) -> HostReport {
    telepad_domain::parse::parse_report(output, parse_swarm)
}
