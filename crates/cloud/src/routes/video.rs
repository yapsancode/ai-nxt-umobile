//! Upload a clip, follow its analysis, and keep its numbers with the floor plan saved from the draft
//! (docs/archive/video-floorplan.md). Uploads: the server computer in open mode, the manager in a room
//! (the auth guard refuses everyone else).

use super::common::*;
use crate::auth::ApiErr as ApiError;
use crate::state::Shared;
use crate::video;
use axum::Json;
use axum::body::Body;
use axum::extract::{Path, State};
use axum::http::{HeaderMap, StatusCode};
use axum::response::{IntoResponse, Response};
use serde_json::{Value, json};
use tokio::io::AsyncWriteExt;
use tokio_stream::StreamExt;

/// `POST /api/video`: the clip's raw bytes (header `X-File-Name`). Streams to disk, starts the job.
pub(super) async fn upload(State(s): State<Shared>, headers: HeaderMap, body: Body) -> Response {
    let (name, ext) = video::clip_name(headers.get("x-file-name").and_then(|v| v.to_str().ok()));
    // Dropped (and the job, its folder and the partial clip deleted) on every early return and
    // when the client disconnects mid-upload; `hand_off` below gives the job to the worker.
    let (guard, dir) = match video::new_job(name) {
        Ok(x) => x,
        Err(e) if e.contains("already") => return ApiError(StatusCode::CONFLICT, e).into_response(),
        Err(e) => return bad(e).into_response(),
    };
    let clip = dir.join(format!("clip.{ext}"));
    let saved = async {
        let mut f = tokio::fs::File::create(&clip)
            .await
            .map_err(|e| internal(format!("Could not save the clip: {e}")))?;
        let mut stream = body.into_data_stream();
        let mut n: u64 = 0;
        while let Some(chunk) = stream.next().await {
            let chunk = chunk.map_err(|e| bad(format!("The upload stopped: {e}")))?;
            n += chunk.len() as u64;
            if n > video::MAX_UPLOAD_BYTES {
                return Err(ApiError(
                    StatusCode::PAYLOAD_TOO_LARGE,
                    format!(
                        "The clip is over {} MB. Trim it to a minute or two.",
                        video::MAX_UPLOAD_BYTES / 1024 / 1024
                    ),
                ));
            }
            f.write_all(&chunk)
                .await
                .map_err(|e| internal(format!("Could not save the clip: {e}")))?;
        }
        f.flush()
            .await
            .map_err(|e| internal(format!("Could not save the clip: {e}")))?;
        if n == 0 {
            return Err(bad("The upload was empty."));
        }
        Ok(())
    }
    .await;
    if let Err(e) = saved {
        return e.into_response(); // `guard` removes the job and the partial clip
    }
    let ai = s.settings().ai_config();
    let job = guard.hand_off();
    video::start(job.clone(), clip, ai, s.http.clone());
    (StatusCode::ACCEPTED, Json(json!({ "job": job }))).into_response()
}

pub(super) async fn get_job(Path(job): Path<String>) -> ApiResult<video::JobView> {
    if !video::valid_job_id(&job) {
        return Err(bad("Not a video job id."));
    }
    video::view(&job).map(Json).ok_or_else(|| {
        ApiError(
            StatusCode::NOT_FOUND,
            "That analysis is no longer on the server.".into(),
        )
    })
}

#[derive(serde::Deserialize)]
pub(super) struct AttachBody {
    site_id: String,
}

/// After the owner saved the draft as a floor plan: keep the clip's numbers with that plan.
pub(super) async fn attach(Path(job): Path<String>, Json(b): Json<AttachBody>) -> ApiResult<Value> {
    let site = b.site_id.trim();
    if !video::valid_job_id(&job) || !video::valid_site_id(site) {
        return Err(bad("Not a valid job or floor plan id."));
    }
    if space::Space::by_id(site).is_none() {
        return Err(ApiError(
            StatusCode::NOT_FOUND,
            format!("There is no floor plan \"{site}\"."),
        ));
    }
    video::attach(&job, site).map_err(bad)?;
    Ok(Json(json!({ "ok": true })))
}

pub(super) async fn for_site(Path(site): Path<String>) -> ApiResult<Value> {
    if !video::valid_site_id(&site) {
        return Err(bad("Not a floor plan id."));
    }
    video::for_site(&site).map(Json).ok_or_else(|| {
        ApiError(
            StatusCode::NOT_FOUND,
            "This floor plan was not drafted from a video.".into(),
        )
    })
}

#[cfg(test)]
mod tests {
    use super::super::testkit::*;
    use axum::extract::ConnectInfo;
    use std::net::SocketAddr;

    fn upload_from(peer: &str, host: &str) -> Request<Body> {
        let mut r = Request::post("/api/video").body(Body::empty()).unwrap();
        r.headers_mut().insert("host", host.parse().unwrap());
        r.extensions_mut()
            .insert(ConnectInfo(peer.parse::<SocketAddr>().unwrap()));
        r
    }

    #[tokio::test]
    async fn in_open_mode_only_the_server_computer_may_upload_a_clip() {
        let (app, _) = app();
        let (st, _) = call(&app, upload_from("192.168.1.20:41000", "192.168.1.5:8080")).await;
        assert_eq!(st, StatusCode::FORBIDDEN, "a phone on the Wi-Fi");
        let mut tunnel = upload_from("127.0.0.1:41000", "localhost:8080");
        tunnel
            .headers_mut()
            .insert("x-forwarded-for", "203.0.113.7".parse().unwrap());
        assert_eq!(call(&app, tunnel).await.0, StatusCode::FORBIDDEN, "behind a tunnel");
        // the server computer gets past the guard (an empty body is then refused as empty)
        let (st, v) = call(&app, upload_from("127.0.0.1:41000", "localhost:8080")).await;
        assert!(st != StatusCode::FORBIDDEN, "{st} {v}");
        // reading a job's status keeps its rule: open to every device
        let mut r = Request::get("/api/video/job-1").body(Body::empty()).unwrap();
        r.extensions_mut()
            .insert(ConnectInfo("192.168.1.20:41000".parse::<SocketAddr>().unwrap()));
        assert!(call(&app, r).await.0 != StatusCode::FORBIDDEN);
    }

    #[tokio::test]
    async fn in_a_room_only_the_manager_may_upload_a_clip() {
        let (app, _) = room_app();
        let (st, _, _) = call_as(&app, "POST", "/api/video", None, None, &[]).await;
        assert_eq!(st, StatusCode::UNAUTHORIZED, "no session");
        let staff = join_as(&app, "Sam", "staff").await;
        let (st, v, _) = call_as(&app, "POST", "/api/video", Some(&staff), None, &[]).await;
        assert_eq!(st, StatusCode::FORBIDDEN, "{v}");
        let boss = join_as(&app, "Tuan", "manager").await;
        let (st, v, _) = call_as(&app, "POST", "/api/video", Some(&boss), None, &[]).await;
        assert!(
            st != StatusCode::FORBIDDEN && st != StatusCode::UNAUTHORIZED,
            "{st} {v}"
        );
    }
}
