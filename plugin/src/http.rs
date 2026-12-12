//! The one place this add-on touches the network.

use std::time::Duration;

/// Largest answer accepted. A full page of parcel outlines over a town is a
/// few megabytes; anything near this is not an answer to our question.
const MAX_BODY: u64 = 64 * 1024 * 1024;

/// GET a URL and return the body as text.
///
/// The error is a sentence for the user. A refusal that the service wraps in
/// an HTTP 200 is not seen here — the engine's reader tells those apart.
pub fn get(url: &str) -> Result<String, String> {
    static AGENT: std::sync::OnceLock<ureq::Agent> = std::sync::OnceLock::new();
    let agent = AGENT.get_or_init(|| {
        ureq::Agent::config_builder()
            .timeout_global(Some(Duration::from_secs(45)))
            .user_agent(concat!("ocs-myktima/", env!("CARGO_PKG_VERSION")))
            .build()
            .new_agent()
    });
    let mut response = agent.get(url).call().map_err(|e| match e {
        ureq::Error::StatusCode(code) => {
            format!("Ο διακομιστής του Κτηματολογίου απάντησε με σφάλμα HTTP {code}.")
        }
        ureq::Error::Timeout(_) => {
            "Ο διακομιστής του Κτηματολογίου δεν απάντησε εγκαίρως.".to_string()
        }
        other => format!("Δεν ήταν δυνατή η σύνδεση με το Κτηματολόγιο ({other})."),
    })?;
    response
        .body_mut()
        .with_config()
        .limit(MAX_BODY)
        .read_to_string()
        .map_err(|e| format!("Η απάντηση του Κτηματολογίου δεν διαβάστηκε ολόκληρη ({e})."))
}
