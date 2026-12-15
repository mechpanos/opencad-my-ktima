//! The one place this add-on touches the network.

use std::time::Duration;

/// Largest answer accepted. A full page of parcel outlines over a town is a
/// few megabytes; anything near this is not an answer to our question.
const MAX_BODY: u64 = 64 * 1024 * 1024;

/// The largest file fetched: a diagram at full size is a few tens of megabytes.
const MAX_FILE: u64 = 256 * 1024 * 1024;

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
            format!("Ο διακομιστής της υπηρεσίας απάντησε με σφάλμα HTTP {code}.")
        }
        ureq::Error::Timeout(_) => {
            "Ο διακομιστής της υπηρεσίας δεν απάντησε εγκαίρως.".to_string()
        }
        other => format!("Δεν ήταν δυνατή η σύνδεση με την υπηρεσία ({other})."),
    })?;
    response
        .body_mut()
        .with_config()
        .limit(MAX_BODY)
        .read_to_string()
        .map_err(|e| format!("Η απάντηση της υπηρεσίας δεν διαβάστηκε ολόκληρη ({e})."))
}

/// Fetch a file. The error is a sentence for the user.
pub fn download(url: &str) -> Result<Vec<u8>, String> {
    download_if_there(url)?.ok_or_else(|| "Ο διακομιστής απάντησε με σφάλμα HTTP 404 για το αρχείο.".to_string())
}

/// Fetch a file that may not exist: `None` when the server says it has no
/// such file, which for a map tile means nothing was photographed there.
pub fn download_if_there(url: &str) -> Result<Option<Vec<u8>>, String> {
    static AGENT: std::sync::OnceLock<ureq::Agent> = std::sync::OnceLock::new();
    let agent = AGENT.get_or_init(|| {
        ureq::Agent::config_builder()
            // A diagram is megabytes, not a few lines of text.
            .timeout_global(Some(Duration::from_secs(300)))
            .user_agent(concat!("ocs-myktima/", env!("CARGO_PKG_VERSION")))
            .build()
            .new_agent()
    });
    let mut response = match agent.get(url).call() {
        Ok(response) => response,
        Err(ureq::Error::StatusCode(404)) => return Ok(None),
        Err(ureq::Error::StatusCode(code)) => {
            return Err(format!("Ο διακομιστής απάντησε με σφάλμα HTTP {code} για το αρχείο."))
        }
        Err(ureq::Error::Timeout(_)) => return Err("Η λήψη του αρχείου δεν ολοκληρώθηκε εγκαίρως.".to_string()),
        Err(other) => return Err(format!("Δεν ήταν δυνατή η λήψη του αρχείου ({other}).")),
    };
    response
        .body_mut()
        .with_config()
        .limit(MAX_FILE)
        .read_to_vec()
        .map(Some)
        .map_err(|e| format!("Το αρχείο δεν κατέβηκε ολόκληρο ({e})."))
}
