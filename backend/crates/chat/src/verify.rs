//! Interactive verification of the Rave device by another of the user's own
//! devices (docs/design/matrix-chat.md §5.2): emoji SAS, no QR codes.
//!
//! One flow per account at a time. Rave can ask ("Verify with another
//! device": a request to all the user's other devices) or answer a request
//! one of them sent. Once both sides are ready the side that asked starts
//! SAS (Rave also starts it when the other side has not within a few
//! seconds); Rave accepts a SAS the other side starts. The user compares the
//! seven emoji and confirms (or says they differ) through the API, which the
//! web app polls.
//!
//! When it is done the other device has signed Rave's device with the
//! user's cross-signing key; the SDK then asks it for the cross-signing and
//! key-backup secrets, and with the backup key fetches the room keys
//! (`BackupDownloadStrategy::OneShot`), so older messages become readable
//! too if the other device shares them.

use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use futures::StreamExt;
use matrix_sdk::encryption::verification::{SasState, SasVerification, Verification, VerificationRequest, VerificationRequestState};
use matrix_sdk::Client;
use serde_json::{json, Value};

/// Rave starts SAS itself when the other side has not after this long.
const START_SAS_AFTER: Duration = Duration::from_secs(3);
/// A finished or cancelled flow is still reported this long.
const KEEP_FINISHED: Duration = Duration::from_secs(600);

#[derive(Default)]
pub struct Verifier {
    flow: Mutex<Option<Flow>>,
}

struct Flow {
    request: VerificationRequest,
    sas: Arc<Mutex<Option<SasVerification>>>,
    task: tokio::task::JoinHandle<()>,
    /// The other device asked.
    incoming: bool,
    started: Instant,
}

impl Drop for Flow {
    fn drop(&mut self) {
        self.task.abort();
    }
}

fn active(f: &Flow) -> bool {
    !(f.request.is_done() || f.request.is_cancelled())
}

impl Verifier {
    /// Another device of the user asks to verify (from the to-device handler).
    /// A request from someone else, or while a flow is running, is left alone.
    pub fn incoming(&self, request: VerificationRequest) {
        if !request.is_self_verification() || request.we_started() {
            return;
        }
        let mut flow = self.flow.lock().unwrap();
        if flow.as_ref().is_some_and(active) {
            return;
        }
        *flow = Some(Flow::new(request, true));
    }

    /// "Verify with another device": ask all the user's other devices.
    pub async fn start(&self, client: &Client) -> Result<(), String> {
        let me = client.user_id().ok_or("not signed in")?.to_owned();
        let identity = client
            .encryption()
            .get_user_identity(&me)
            .await
            .map_err(|e| format!("identity: {e}"))?
            .ok_or(NO_IDENTITY)?;
        // Cancel one still running first: only one at a time.
        let old = self.flow.lock().unwrap().take();
        if let Some(old) = old.filter(active) {
            let _ = old.request.cancel().await;
        }
        let request = identity.request_verification().await.map_err(|e| format!("verification request: {e}"))?;
        *self.flow.lock().unwrap() = Some(Flow::new(request, false));
        Ok(())
    }

    fn request(&self) -> Result<VerificationRequest, String> {
        self.flow.lock().unwrap().as_ref().map(|f| f.request.clone()).ok_or_else(|| NO_FLOW.to_string())
    }

    fn sas(&self) -> Result<SasVerification, String> {
        self.flow.lock().unwrap().as_ref().and_then(|f| f.sas.lock().unwrap().clone()).ok_or_else(|| NO_EMOJI.to_string())
    }

    /// Accept the other device's request.
    pub async fn accept(&self) -> Result<(), String> {
        self.request()?.accept().await.map_err(|e| format!("accept: {e}"))
    }

    /// The emoji match on both devices.
    pub async fn confirm(&self) -> Result<(), String> {
        self.sas()?.confirm().await.map_err(|e| format!("confirm: {e}"))
    }

    /// The emoji differ: cancel as a mismatch.
    pub async fn mismatch(&self) -> Result<(), String> {
        self.sas()?.mismatch().await.map_err(|e| format!("mismatch: {e}"))
    }

    pub async fn cancel(&self) -> Result<(), String> {
        let request = self.request()?;
        let sas = self.sas().ok();
        match sas {
            Some(s) if !s.is_done() && !s.is_cancelled() => s.cancel().await.map_err(|e| format!("cancel: {e}")),
            _ => request.cancel().await.map_err(|e| format!("cancel: {e}")),
        }
    }

    /// `{phase, incoming, emoji, other_device, cancel_reason, cancelled_by_us}`
    /// for the web app; `phase` is `none`, `incoming` (the other device asks:
    /// accept or cancel), `waiting` (for the other device), `emoji` (compare
    /// and confirm), `confirmed` (waiting for the other side's confirmation),
    /// `done` or `cancelled`.
    pub fn state(&self) -> Value {
        let mut guard = self.flow.lock().unwrap();
        if guard.as_ref().is_some_and(|f| !active(f) && f.started.elapsed() > KEEP_FINISHED) {
            *guard = None;
        }
        let Some(f) = guard.as_ref() else { return json!({ "phase": "none" }) };
        let sas = f.sas.lock().unwrap().clone();
        let mut emoji = Value::Null;
        let mut other_device = Value::Null;
        let phase = match (f.request.state(), &sas) {
            (VerificationRequestState::Cancelled(_), _) => "cancelled",
            (_, Some(s)) => {
                other_device = json!({
                    "device_id": s.other_device().device_id().as_str(),
                    "name": s.other_device().display_name(),
                });
                match s.state() {
                    SasState::KeysExchanged { .. } => {
                        emoji = emoji_json(s);
                        "emoji"
                    }
                    SasState::Confirmed => "confirmed",
                    SasState::Done { .. } => "done",
                    SasState::Cancelled(_) => "cancelled",
                    _ => "waiting",
                }
            }
            (VerificationRequestState::Done, None) => "done",
            (VerificationRequestState::Requested { other_device_data, .. }, None) => {
                other_device = json!({
                    "device_id": other_device_data.device_id().as_str(),
                    "name": other_device_data.display_name(),
                });
                if f.incoming { "incoming" } else { "waiting" }
            }
            (_, None) => "waiting",
        };
        let cancel = f.request.cancel_info().or_else(|| sas.as_ref().and_then(|s| s.cancel_info()));
        json!({
            "phase": phase,
            "incoming": f.incoming,
            "emoji": emoji,
            "other_device": other_device,
            "cancel_reason": cancel.as_ref().map(|c| c.reason()),
            "cancelled_by_us": cancel.as_ref().map(|c| c.cancelled_by_us()),
        })
    }
}

/// The account has no cross-signing identity yet: nothing to verify with.
pub const NO_IDENTITY: &str = "This account has no cross-signing yet: set up secure backup in another Matrix app first";
pub const NO_FLOW: &str = "No verification in progress";
pub const NO_EMOJI: &str = "No emoji to compare yet";

/// The seven emoji: `[{symbol, description}]`.
fn emoji_json(s: &SasVerification) -> Value {
    match s.emoji() {
        Some(list) => list.iter().map(|e| json!({ "symbol": e.symbol, "description": e.description })).collect(),
        None => Value::Null,
    }
}

impl Flow {
    fn new(request: VerificationRequest, incoming: bool) -> Self {
        let sas = Arc::new(Mutex::new(None));
        let task = tokio::spawn(drive(request.clone(), sas.clone()));
        Flow { request, sas, task, incoming, started: Instant::now() }
    }
}

/// Follow a request until it becomes SAS (start it or accept it), then the
/// SAS until it ends.
async fn drive(request: VerificationRequest, slot: Arc<Mutex<Option<SasVerification>>>) {
    let mut changes = request.changes();
    let mut state = request.state();
    loop {
        match state {
            VerificationRequestState::Ready { .. } => {
                // The side that asked starts; Rave starts anyway when the
                // other side does not within a few seconds.
                let wait = if request.we_started() { Duration::ZERO } else { START_SAS_AFTER };
                match tokio::time::timeout(wait, changes.next()).await {
                    Ok(Some(next)) => {
                        state = next;
                        continue;
                    }
                    Ok(None) => return,
                    Err(_) => match request.start_sas().await {
                        Ok(Some(sas)) => return follow_sas(sas, slot).await,
                        Ok(None) => {}
                        Err(e) => tracing::warn!(error = %e, "Matrix: could not start SAS"),
                    },
                }
            }
            VerificationRequestState::Transitioned { verification: Verification::SasV1(sas) } => {
                return follow_sas(sas, slot).await;
            }
            VerificationRequestState::Done | VerificationRequestState::Cancelled(_) => return,
            _ => {}
        }
        match changes.next().await {
            Some(next) => state = next,
            None => return,
        }
    }
}

async fn follow_sas(sas: SasVerification, slot: Arc<Mutex<Option<SasVerification>>>) {
    *slot.lock().unwrap() = Some(sas.clone());
    // Accept when the other device sent the start. `we_started` says who
    // asked for the verification, not who started the SAS.
    if matches!(sas.state(), SasState::Started { .. })
        && let Err(e) = sas.accept().await
    {
        tracing::warn!(error = %e, "Matrix: could not accept SAS");
    }
    let mut changes = sas.changes();
    while let Some(s) = changes.next().await {
        match s {
            SasState::Done { .. } => {
                tracing::info!("Matrix: device verified by another of the user's devices");
                return;
            }
            SasState::Cancelled(c) => {
                tracing::info!(reason = c.reason(), "Matrix: verification cancelled");
                return;
            }
            _ => {}
        }
    }
}
