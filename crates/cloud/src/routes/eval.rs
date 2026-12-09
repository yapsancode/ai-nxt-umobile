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
            // 20 seeds (~3 s of CPU, run once per site, then cached): with 3 seeds the averages
            // swung by ~30 % between draws, which is too noisy to quote.
            let id = space.id.clone();
            let seeds: Vec<u64> = (1..=sim::eval::EVAL_RUNS).collect();
            let e = tokio::task::spawn_blocking(move || sim::evaluate(&space, &seeds))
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
