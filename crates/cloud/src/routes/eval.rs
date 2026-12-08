//! Evaluation: simulated-run metrics for the active site, computed once and cached.

use super::common::*;
use crate::state::Shared;
use axum::Json;
use axum::extract::State;
use sim::Evaluation;

pub(super) async fn get_evaluation(State(s): State<Shared>) -> ApiResult<Evaluation> {
    let space = s.space();
    let cached = s.lock().evals.get(&space.id).cloned();
    let mut ev = match cached {
        Some(e) => e,
        None => {
            // ~2 s of CPU; computed once per site, then cached.
            let id = space.id.clone();
            let e = tokio::task::spawn_blocking(move || sim::evaluate(&space, &[1, 2, 3]))
                .await
                .map_err(|e| internal(format!("evaluation failed: {e}")))?;
            s.lock().evals.insert(id, e.clone());
            e
        }
    };
    // The one number that is not simulated: measured from live use.
    ev.operator_decision_s = s.lock().operator_decision_s();
    Ok(Json(ev))
}
