//! Evaluation: simulated-run metrics for the active site, computed once and cached.
//! The cache holds one cell per site id, so two requests for the same site share one run, and
//! `warm` fills it in the background after startup, a site switch or a plan save.

use super::common::*;
use crate::state::Shared;
use axum::Json;
use axum::extract::State;
use sim::Evaluation;
use std::sync::Arc;

/// The evaluation of the active site: cached, or computed once (concurrent callers wait for it).
pub(crate) async fn evaluation(s: &Shared) -> Result<Evaluation, String> {
    let space = s.space();
    let cell = {
        let mut inner = s.lock();
        Arc::clone(inner.evals.entry(space.id.clone()).or_default())
    }; // the state lock is released before any compute
    cell.get_or_try_init(|| async move {
        // 20 seeds (~3 s of CPU, run once per site, then cached): with 3 seeds the averages
        // swung by ~30 % between draws, which is too noisy to quote.
        let seeds: Vec<u64> = (1..=sim::eval::EVAL_RUNS).collect();
        tokio::task::spawn_blocking(move || sim::evaluate(&space, &seeds))
            .await
            .map_err(|e| format!("evaluation failed: {e}"))
    })
    .await
    .cloned()
}

/// Drop the cached evaluation of a site (its plan changed or was deleted).
pub(crate) fn forget(s: &Shared, site_id: &str) {
    s.lock().evals.remove(site_id);
}

/// Compute the active site's evaluation (and today's staffing plan, when history exists) in the
/// background so the first request finds it ready or waits for the run already in flight.
pub(crate) fn warm(s: &Shared) {
    if !s.warm_caches.load(std::sync::atomic::Ordering::Relaxed) {
        return;
    }
    let s = s.clone();
    tokio::spawn(async move {
        let _ = evaluation(&s).await;
        super::staffing::warm_today(&s).await;
    });
}

pub(super) async fn get_evaluation(State(s): State<Shared>) -> ApiResult<Evaluation> {
    let mut ev = evaluation(&s).await.map_err(internal)?;
    // The one number that is not simulated: measured from live use.
    ev.operator_decision_s = s.lock().operator_decision_s();
    Ok(Json(ev))
}

#[cfg(test)]
mod tests {
    use super::super::testkit::*;
    use std::sync::Arc;

    fn eval_cell_ready(s: &Shared) -> bool {
        let id = s.space().id;
        s.lock().evals.get(&id).is_some_and(|c| c.initialized())
    }

    #[tokio::test]
    async fn concurrent_requests_share_one_run_and_a_resave_clears_the_cache() {
        let (app, s) = app();
        let (a, b) = tokio::join!(call(&app, get("/api/evaluation")), call(&app, get("/api/evaluation")));
        assert_eq!((a.0, b.0), (StatusCode::OK, StatusCode::OK));
        assert_eq!(a.1["runs"], b.1["runs"]);
        assert!(eval_cell_ready(&s));
        // a custom plan: evaluated, re-saved with a different floor, evaluation must be dropped
        let mut plan = serde_json::to_value(space::Space::demo_concourse()).unwrap();
        plan["id"] = json!("");
        plan["name"] = json!("Cache test plan");
        let (st, info, _) = call_as(&app, "POST", "/api/spaces", None, Some(plan.clone()), &[]).await;
        assert_eq!(st, StatusCode::OK, "{info}");
        let id = info["id"].as_str().unwrap().to_string();
        // pretend this plan was evaluated before (a real run would take seconds)
        let seeded = a.1.clone();
        let ev: sim::Evaluation = serde_json::from_value(seeded).unwrap();
        s.lock()
            .evals
            .insert(id.clone(), Arc::new(tokio::sync::OnceCell::new_with(Some(ev))));
        plan["id"] = json!(id);
        plan["name"] = json!("Cache test plan, edited");
        let (st, _, _) = call_as(&app, "POST", "/api/spaces", None, Some(plan), &[]).await;
        assert_eq!(st, StatusCode::OK);
        assert!(
            !s.lock().evals.contains_key(&id),
            "a re-save clears that plan's old evaluation"
        );
        assert!(eval_cell_ready(&s), "the active site's evaluation is untouched");
        s.lock().evals.insert(id.clone(), Arc::default());
        let (st, _) = call(&app, delete(format!("/api/spaces/{id}"))).await;
        assert_eq!(st, StatusCode::OK);
        assert!(!s.lock().evals.contains_key(&id), "delete clears the entry");
    }
}
