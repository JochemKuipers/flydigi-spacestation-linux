//! Catalog check at daemon start / when pad fw is known.

use flydigi_core::firmware::{self, CatalogEntry};
use tracing::{info, warn};

use crate::state::DaemonState;

/// Fetch SS3 f4 catalog into daemon state (does not need the pad).
pub fn fetch_catalog(st: &mut DaemonState) {
    match ureq::get(firmware::CATALOG_URL)
        .set("User-Agent", "flydigi-spacestation-linux")
        .call()
    {
        Ok(resp) => match resp.into_string() {
            Ok(body) => match firmware::parse_catalog_json(&body) {
                Ok(entry) => {
                    info!(
                        version = %entry.version,
                        "firmware catalog fetched"
                    );
                    st.catalog = Some(entry);
                    reevaluate_update(st);
                }
                Err(e) => warn!(error = %e, "firmware catalog parse failed"),
            },
            Err(e) => warn!(error = %e, "firmware catalog body failed"),
        },
        Err(e) => warn!(error = %e, "firmware catalog fetch failed"),
    }
}

/// Compare pad fw to catalog; set `update_available` when catalog is newer.
pub fn reevaluate_update(st: &mut DaemonState) {
    let Some(cat) = st.catalog.as_ref() else {
        st.update_available = false;
        return;
    };
    let Some(pad) = st.firmware.as_deref() else {
        st.update_available = false;
        return;
    };
    st.update_available = firmware::version_is_newer(&cat.version, pad);
    if st.update_available {
        info!(
            catalog = %cat.version,
            pad,
            "firmware update available"
        );
    }
}

#[allow(dead_code)]
pub fn catalog_snapshot(st: &DaemonState) -> Option<&CatalogEntry> {
    st.catalog.as_ref()
}
