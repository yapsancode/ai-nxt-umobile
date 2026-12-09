// "New from video": pick a clip, upload to the Flowline server, poll the job, then open the draft in the editor.
import { useEffect, useRef, useState } from 'react'
import { api } from '../api/client'
import type { VideoJob, VideoStage } from '../api/types/video'

const MAX_BYTES = 200 * 1024 * 1024
export const VIDEO_STASH = 'flowline.videoDraft'

const STAGE: Record<VideoStage, string> = {
  queued: 'Waiting to start',
  detect: 'Finding people',
  layout: 'Drawing the floor',
  hy4: 'The AI looks at one blurred frame',
  done: 'Done',
  error: 'Stopped',
}

const size = (n: number) => (n >= 1e6 ? `${(n / 1e6).toFixed(1)} MB` : `${Math.max(1, Math.round(n / 1e3))} KB`)

export function VideoUpload({ onClose }: { onClose: () => void }) {
  const [file, setFile] = useState<File | null>(null)
  const [err, setErr] = useState('')
  const [busy, setBusy] = useState(false)
  const [job, setJob] = useState<VideoJob | null>(null)
  const alive = useRef(true)
  const timer = useRef<number | null>(null)

  useEffect(() => {
    alive.current = true
    return () => {
      alive.current = false
      if (timer.current) window.clearTimeout(timer.current)
    }
  }, [])

  const poll = (id: string) => {
    api
      .videoJob(id)
      .then((j) => {
        if (!alive.current) return
        setJob(j)
        if (j.stage === 'error' || j.error) {
          setErr(j.error ?? 'The analysis failed.')
          setBusy(false)
        } else if (j.stage === 'done' && j.draft) {
          sessionStorage.setItem(VIDEO_STASH, JSON.stringify({ job: j.job, draft: j.draft }))
          window.location.hash = `#/floors/edit?video=${encodeURIComponent(j.job)}`
        } else timer.current = window.setTimeout(() => poll(id), 2000)
      })
      .catch((e: unknown) => {
        if (!alive.current) return
        setErr(e instanceof Error ? e.message : String(e))
        setBusy(false)
      })
  }

  const pick = (f: File | null) => {
    setErr('')
    if (f && f.size > MAX_BYTES) {
      setFile(null)
      setErr(`That clip is ${size(f.size)}. The limit is 200 MB; trim it and try again.`)
      return
    }
    setFile(f)
  }

  const start = () => {
    if (!file) return
    setBusy(true)
    setErr('')
    api
      .videoUpload(file)
      .then(({ job: id }) => {
        if (!alive.current) return
        setJob({ job: id, stage: 'queued', pct: 0, message: '', elapsed_s: 0, file_name: file.name, draft: null, error: null })
        poll(id)
      })
      .catch((e: unknown) => {
        if (!alive.current) return
        setErr(e instanceof Error ? e.message : String(e))
        setBusy(false)
      })
  }

  return (
    <section className="vu-card" aria-label="New floor plan from video">
      <div className="vu-head">
        <b>New floor plan from a video</b>
        <button type="button" className="fe-x" aria-label={busy ? 'Cancel' : 'Close'} onClick={onClose}>
          ×
        </button>
      </div>
      <p className="muted small vu-priv">The clip goes only to your Flowline server, is deleted after analysis, and only positions and timestamps are kept. With an AI key set, the model sees one still frame with everyone blurred.</p>
      {!busy && (
        <div className="vu-row">
          <input type="file" accept="video/*" aria-label="Video clip" onChange={(e) => pick(e.target.files?.[0] ?? null)} />
          {file && (
            <span className="mono small">
              {file.name} · {size(file.size)}
            </span>
          )}
          <button type="button" className="btn small primary" disabled={!file} onClick={start}>
            Upload
          </button>
        </div>
      )}
      {busy && (
        <div className="vu-prog" role="status">
          <div className="vu-bar" aria-hidden="true">
            <i style={{ width: `${Math.min(100, Math.max(2, job?.pct ?? 0))}%` }} />
          </div>
          <div className="small">
            {job ? STAGE[job.stage] : 'Uploading…'} · {Math.round(job?.pct ?? 0)}% · <span className="mono">{Math.round(job?.elapsed_s ?? 0)} s</span>
          </div>
          <div className="muted small">About 2–4 min for a 1-minute clip</div>
          <button type="button" className="btn small" onClick={onClose}>
            Cancel
          </button>
        </div>
      )}
      {err && (
        <div className="err" role="alert">
          {err}
        </div>
      )}
    </section>
  )
}
