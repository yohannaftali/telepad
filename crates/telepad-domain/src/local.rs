//! My Computer (#129): what a quick read keeps from the last full one.

use crate::model::HostReport;

/// Facts read only on a slow read (#211), kept from the last report.
pub fn keep_slow(new: &mut HostReport, prev: &HostReport) {
    if new.apps.is_none() {
        new.apps.clone_from(&prev.apps);
    }
    if new.features.is_none() && new.features_error.is_none() {
        new.features.clone_from(&prev.features);
        new.features_error.clone_from(&prev.features_error);
    }
    if new.os_id == "windows" && new.gpus.is_empty() {
        new.gpus.clone_from(&prev.gpus);
    }
    if new.os_id == "windows" {
        new.maintenance.updates = prev.maintenance.updates;
        new.maintenance
            .last_update
            .clone_from(&prev.maintenance.last_update);
    }
}
