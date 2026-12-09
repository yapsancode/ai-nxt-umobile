// Floor-plan editor: draw any space (walls, doors, shelves, walkway, queue area, checkouts) and save it as a `Space`.
// Routes: #/floors/new (start screen) and #/floors/edit?id=<site id> (opens that plan; built-in plans
// open as a copy). The list of plans is its own page, #/floors (FloorPlans.tsx).
import { useCallback, useEffect, useMemo, useReducer, useRef, useState } from 'react'
import { ApiError, api } from '../api/client'
import type { SiteInfo, Space } from '../api/types'
import type { VideoDraft } from '../api/types/video'
import { VIDEO_STASH } from '../components/VideoUpload'
import { VideoDraftCard } from '../components/editor/VideoDraftCard'
import { type ConfirmOpts, askConfirm } from '../components/ConfirmDialog'
import '../components/editor/editor.css'
import { Canvas } from '../components/editor/Canvas'
import { type Precheck, precheck } from '../components/editor/check'
import { EIcon } from '../components/editor/icons'
import { Checklist, Properties, type ServerCheck, Toolbar } from '../components/editor/Panels'
import { StartScreen } from '../components/editor/StartScreen'
import {
  type Sel,
  type Tool,
  blankSpace,
  deleteSel,
  duplicateSel,
  historyReduce,
  moveSel,
  normaliseSpace,
  selExists,
} from '../components/editor/model'

const editParam = (): string | null => {
  const m = /[?&](?:id|edit)=([^&]+)/.exec(window.location.hash)
  return m ? decodeURIComponent(m[1]) : null
}

const videoParam = (): string | null => {
  const m = /[?&]video=([^&]+)/.exec(window.location.hash)
  return m ? decodeURIComponent(m[1]) : null
}

const DISCARD: ConfirmOpts = {
  title: 'Discard your unsaved changes?',
  body: 'The plan you are editing has changes that are not saved.',
  confirm: 'Discard',
  cancel: 'Keep editing',
  danger: true,
}
const slug = (s: string) => s.toLowerCase().replace(/[^a-z0-9]+/g, '-').replace(/^-|-$/g, '') || 'floor-plan'

export function FloorEditor() {
  const [hist, dispatch] = useReducer(historyReduce, { past: [], present: blankSpace('', 12, 8), future: [] })
  const space = hist.present
  const [started, setStarted] = useState(false)
  const [name, setName] = useState('')
  const [savedId, setSavedId] = useState('') // id of the custom plan being edited ('' = new)
  const [sel, setSel] = useState<Sel | null>(null)
  const [tool, setTool] = useState<Tool>('select')
  const [snapOn, setSnapOn] = useState(true)
  const [doorLabel, setDoorLabel] = useState('Entry')
  const [fitKey, setFitKey] = useState(0)
  const [sites, setSites] = useState<SiteInfo[] | null>(null)
  const [sitesError, setSitesError] = useState('')
  const [loading, setLoading] = useState('')
  const [notice, setNotice] = useState('')
  const [server, setServer] = useState<ServerCheck>({ state: 'idle' })
  const [saving, setSaving] = useState(false)
  const [saveError, setSaveError] = useState('')
  const [saved, setSaved] = useState<SiteInfo | null>(null)
  const [videoDraft, setVideoDraft] = useState<VideoDraft | null>(null)
  const videoJob = useRef<string | null>(null) // job last opened
  const attachJob = useRef<string | null>(null) // job still to attach to its saved plan
  const savedSnap = useRef<{ space: Space; name: string } | null>(null)
  const importRef = useRef<HTMLInputElement>(null)

  const dirty = started && (!savedSnap.current || savedSnap.current.space !== space || savedSnap.current.name !== name)
  const pre: Precheck = useMemo(() => precheck(space), [space])

  // ---- start / load
  const begin = useCallback((s: Space, nm: string, id: string, clean = false) => {
    dispatch({ t: 'reset', s })
    setName(nm)
    setSavedId(id)
    setSel(null)
    setTool('select')
    setStarted(true)
    setSaved(null)
    setSaveError('')
    setServer({ state: 'idle' })
    setFitKey((k) => k + 1)
    savedSnap.current = clean ? { space: s, name: nm } : null
  }, [])

  const loadSite = useCallback(
    async (info: SiteInfo, copy: boolean, list: SiteInfo[]) => {
      setLoading(`Opening ${info.name}…`)
      try {
        let raw: Space
        try {
          raw = await api.siteSpace(info.id)
        } catch (e) {
          // older server: only the live floor can be read
          const active = list.find((x) => x.active)
          if (active && active.id === info.id) raw = await api.space()
          else throw e
        }
        const n = normaliseSpace(raw)
        if ('error' in n) throw new Error(n.error)
        if (info.custom && !copy) begin({ ...n.space, id: info.id, name: info.name }, info.name, info.id, true)
        else begin({ ...n.space, id: '', name: `Copy of ${info.name}` }, `Copy of ${info.name}`, '')
        setNotice('')
      } catch (e) {
        setNotice(
          e instanceof ApiError && e.status === 404
            ? `Could not open “${info.name}”: the server cannot send this plan yet (server update needed).`
            : `Could not open “${info.name}”: ${e instanceof Error ? e.message : String(e)}`,
        )
      } finally {
        setLoading('')
      }
    },
    [begin],
  )

  // #/floors/edit?video=<job>: open the draft the upload stashed, as a new unsaved plan
  const openVideo = useCallback(() => {
    const job = videoParam()
    if (!job || videoJob.current === job) return
    try {
      const st = JSON.parse(sessionStorage.getItem(VIDEO_STASH) ?? 'null') as { job: string; draft: VideoDraft } | null
      if (!st || st.job !== job || !st.draft) throw new Error('missing')
      const n = normaliseSpace(st.draft.space)
      if ('error' in n) throw new Error(n.error)
      videoJob.current = job
      attachJob.current = job
      begin({ ...n.space, id: '' }, st.draft.space.name || n.space.name, '')
      setVideoDraft(st.draft)
      setNotice('')
    } catch {
      setNotice('That video draft is no longer here; upload the clip again.')
    }
  }, [begin])

  useEffect(() => {
    if (videoParam()) openVideo()
    let dead = false
    void api
      .sites()
      .then((list) => {
        if (dead) return
        setSites(list)
        const id = editParam()
        const info = id ? list.find((x) => x.id === id) : undefined
        if (id && !info) setNotice(`No floor plan called “${id}”.`)
        if (info) void loadSite(info, false, list)
      })
      .catch((e: unknown) => !dead && setSitesError(e instanceof Error ? e.message : String(e)))
    return () => {
      dead = true
    }
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [])

  // opening another plan through the address bar while the editor is open
  useEffect(() => {
    const f = () => {
      if (videoParam()) {
        if (!started || videoJob.current !== videoParam()) openVideo()
        return
      }
      const id = editParam()
      const info = id ? sites?.find((x) => x.id === id) : undefined
      if (info && sites && (!started || savedId !== info.id)) {
        void (async () => {
          if (dirty && !(await askConfirm(DISCARD))) return
          void loadSite(info, false, sites)
        })()
      }
    }
    window.addEventListener('hashchange', f)
    return () => window.removeEventListener('hashchange', f)
  })

  useEffect(() => {
    if (!notice) return
    const t = window.setTimeout(() => setNotice(''), 9000)
    return () => window.clearTimeout(t)
  }, [notice])

  // ---- editing
  const commit = useCallback((next: Space, nextSel?: Sel | null) => {
    dispatch({ t: 'commit', s: next })
    if (nextSel !== undefined) setSel(nextSel)
    setSaved(null)
  }, [])

  const undo = () => dispatch({ t: 'undo' })
  const redo = () => dispatch({ t: 'redo' })
  useEffect(() => {
    if (sel && !selExists(space, sel)) setSel(null)
  }, [space, sel])

  const del = useCallback(() => {
    if (!sel) return
    commit(deleteSel(space, sel), null)
  }, [sel, space, commit])
  const dup = useCallback(() => {
    if (!sel) return
    const r = duplicateSel(space, sel)
    if (r) commit(r.space, r.sel)
  }, [sel, space, commit])

  useEffect(() => {
    if (!started) return
    const typing = (t: EventTarget | null) => t instanceof HTMLElement && (/^(INPUT|TEXTAREA|SELECT)$/.test(t.tagName) || t.isContentEditable)
    const f = (e: KeyboardEvent) => {
      if (typing(e.target)) return
      const mod = e.ctrlKey || e.metaKey
      const k = e.key.toLowerCase()
      if (mod && k === 'z') {
        e.preventDefault()
        dispatch({ t: e.shiftKey ? 'redo' : 'undo' })
      } else if (mod && k === 'y') {
        e.preventDefault()
        dispatch({ t: 'redo' })
      } else if (mod && k === 'd') {
        e.preventDefault()
        dup()
      } else if (k === 'delete' || k === 'backspace') {
        if (sel) {
          e.preventDefault()
          del()
        }
      } else if (k === 'escape') {
        if (tool !== 'select') setTool('select')
        else setSel(null)
      } else if (sel && k.startsWith('arrow')) {
        e.preventDefault()
        const d = e.shiftKey ? 0.5 : 0.1
        const dx = k === 'arrowleft' ? -d : k === 'arrowright' ? d : 0
        const dy = k === 'arrowup' ? -d : k === 'arrowdown' ? d : 0
        commit(moveSel(space, sel, dx, dy), sel)
      }
    }
    window.addEventListener('keydown', f)
    return () => window.removeEventListener('keydown', f)
  }, [started, sel, tool, space, del, dup, commit])

  // ---- server check (debounced); the local pre-check above always runs
  useEffect(() => {
    if (!started) return
    let live = true
    setServer((s) => (s.state === 'idle' ? { state: 'checking' } : s))
    const t = window.setTimeout(() => {
      api
        .checkSpace({ ...space, name: name || space.name })
        .then((res) => live && setServer({ state: 'ok', res }))
        .catch((e: unknown) => {
          if (!live) return
          if (e instanceof ApiError && (e.status === 404 || e.status === 405)) setServer({ state: 'unavailable' })
          else setServer({ state: 'error', message: e instanceof Error ? e.message : String(e) })
        })
    }, 600)
    return () => {
      live = false
      window.clearTimeout(t)
    }
  }, [space, name, started])

  const blocked = pre.errors.length > 0 || (server.state === 'ok' && !server.res.ok)

  // ---- save / export / import
  const save = async () => {
    setSaving(true)
    setSaveError('')
    try {
      const info = await api.saveSpace({ ...space, id: savedId, name: name.trim() })
      setSavedId(info.id)
      setSaved(info)
      savedSnap.current = { space, name }
      setSites((cur) => (cur ? [...cur.filter((x) => x.id !== info.id), info] : cur))
      if (attachJob.current) {
        const job = attachJob.current
        attachJob.current = null
        sessionStorage.removeItem(VIDEO_STASH)
        api.videoAttach(job, info.id).catch((e: unknown) => console.warn('video attach failed', e))
      }
    } catch (e) {
      setSaveError(
        e instanceof ApiError && (e.status === 404 || e.status === 405)
          ? 'The server cannot save floor plans yet (server update needed). Export JSON to keep your work.'
          : e instanceof Error
            ? e.message
            : String(e),
      )
    } finally {
      setSaving(false)
    }
  }

  const useNow = async () => {
    if (!saved) return
    setSaving(true)
    setSaveError('')
    try {
      await api.setSite(saved.id)
      window.location.hash = '#/'
    } catch (e) {
      setSaveError(e instanceof Error ? e.message : String(e))
    } finally {
      setSaving(false)
    }
  }

  const exportJson = () => {
    const blob = new Blob([JSON.stringify({ ...space, name: name || space.name }, null, 2)], { type: 'application/json' })
    const url = URL.createObjectURL(blob)
    const a = document.createElement('a')
    a.href = url
    a.download = `${slug(name || space.name)}.json`
    document.body.appendChild(a)
    a.click()
    a.remove()
    window.setTimeout(() => URL.revokeObjectURL(url), 1000)
  }

  const importFile = async (f: File) => {
    try {
      if (f.size > 5_000_000) throw new Error('the file is larger than 5 MB')
      const parsed: unknown = JSON.parse(await f.text())
      const n = normaliseSpace(parsed)
      if ('error' in n) {
        setNotice(n.error)
        return
      }
      const nm = n.space.name
      if (started) {
        commit({ ...n.space, id: savedId }, null)
        setName(nm)
        setFitKey((k) => k + 1)
      } else begin({ ...n.space, id: '' }, nm, '')
      setNotice(`Imported “${nm}”.`)
    } catch (e) {
      setNotice(`That file could not be read: ${e instanceof Error ? e.message : String(e)}`)
    }
  }

  const startOver = async () => {
    if (dirty && !(await askConfirm(DISCARD))) return
    setStarted(false)
    setSel(null)
    if (editParam()) window.location.hash = '#/floors/new'
  }

  // ---- render
  if (!started) {
    return (
      <div className="fe">
        <div className="fe-back">
          <a className="btn small" href="#/floors">
            ← Floor plans
          </a>
        </div>
        {notice && (
          <div className="fe-notice" role="status">
            {notice}
            <button type="button" className="fe-x" aria-label="Dismiss" onClick={() => setNotice('')}>
              ×
            </button>
          </div>
        )}
        <StartScreen
          sites={sites}
          sitesError={sitesError}
          loading={loading}
          onBlank={(nm, w, d) => begin(blankSpace(nm, w, d), nm, '')}
          onSite={(info, copy) => sites && void loadSite(info, copy, sites)}
          onImport={(f) => void importFile(f)}
        />
      </div>
    )
  }

  return (
    <div className="fe">
      <header className="fe-head">
        <a
          className="btn small"
          href="#/floors"
          onClick={(e) => {
            if (!dirty) return
            // hold the link, ask in the app's own dialog, then follow it on "Leave"
            e.preventDefault()
            void askConfirm({ title: 'Leave the editor?', body: 'Your unsaved changes will be lost.', confirm: 'Leave', cancel: 'Keep editing', danger: true }).then(
              (yes) => {
                if (yes) window.location.hash = '#/floors'
              },
            )
          }}
          title="Back to all floor plans"
        >
          ← Floor plans
        </a>
        <label className="fe-name">
          <span className="sr">Floor plan name</span>
          <input type="text" value={name} placeholder="Name this floor plan" onChange={(e) => setName(e.target.value)} onKeyDown={(e) => e.stopPropagation()} />
        </label>
        {savedId && <span className="fe-badge mono">editing saved plan</span>}
        {dirty && <span className="fe-badge amber mono">unsaved</span>}
        <span className="spacer" />
        <button type="button" className="fe-ib" onClick={undo} disabled={hist.past.length === 0} title="Undo (Ctrl+Z)" aria-label="Undo">
          <EIcon name="undo" size={18} />
        </button>
        <button type="button" className="fe-ib" onClick={redo} disabled={hist.future.length === 0} title="Redo (Ctrl+Shift+Z)" aria-label="Redo">
          <EIcon name="redo" size={18} />
        </button>
        <button type="button" className="btn small" onClick={exportJson} title="Download this plan as a JSON file">
          <EIcon name="download" size={15} /> Export
        </button>
        <button type="button" className="btn small" onClick={() => importRef.current?.click()} title="Open a plan from a JSON file">
          <EIcon name="upload" size={15} /> Import
        </button>
        <input
          ref={importRef}
          type="file"
          accept="application/json,.json"
          hidden
          onChange={(e) => {
            const f = e.target.files?.[0]
            e.target.value = ''
            if (f) void importFile(f)
          }}
        />
        <button type="button" className="btn small" onClick={startOver}>
          New / open…
        </button>
      </header>
      {notice && (
        <div className="fe-notice" role="status">
          {notice}
          <button type="button" className="fe-x" aria-label="Dismiss" onClick={() => setNotice('')}>
            ×
          </button>
        </div>
      )}
      <div className="fe-body">
        <Toolbar tool={tool} onTool={setTool} doorLabel={doorLabel} onDoorLabel={setDoorLabel} />
        <Canvas
          space={space}
          sel={sel}
          tool={tool}
          snapOn={snapOn}
          doorLabel={doorLabel}
          fitKey={fitKey}
          onSel={setSel}
          onChange={commit}
          onTool={setTool}
          onSnap={setSnapOn}
        />
        <aside className="fe-side">
          <div className="fe-panel fe-panel-props">
            <Properties space={space} sel={sel} onChange={commit} onDelete={del} onDuplicate={dup} />
          </div>
          {videoDraft && <VideoDraftCard draft={videoDraft} onDismiss={() => setVideoDraft(null)} />}
          <div className="fe-panel fe-panel-check">
            <Checklist
              space={space}
              pre={pre}
              server={server}
              onSelect={(s) => {
                setTool('select')
                setSel(s)
              }}
            />
          </div>
          <div className="fe-panel fe-save">
            {saved ? (
              <>
                <p className="fe-saved">
                  <b aria-hidden="true">✓</b> Saved “{saved.name}”.
                </p>
                <div className="fe-save-row">
                  <button type="button" className="btn primary" disabled={saving} onClick={() => void useNow()} title="Switches the live floor to this plan (the demo restarts on it)">
                    Use this floor plan now
                  </button>
                  <button type="button" className="btn" onClick={() => setSaved(null)}>
                    Keep editing
                  </button>
                </div>
              </>
            ) : (
              <button type="button" className="btn primary fe-save-btn" disabled={saving || blocked || !name.trim()} onClick={() => void save()}>
                {saving ? 'Saving…' : savedId ? 'Save changes' : 'Save floor plan'}
              </button>
            )}
            {!saved && !name.trim() && <p className="fe-sub">Give the floor plan a name to save it.</p>}
            {!saved && blocked && name.trim() && <p className="fe-sub">Fix the ✗ items above to save.</p>}
            {saveError && (
              <p className="fe-sub bad" role="alert">
                {saveError}
              </p>
            )}
          </div>
        </aside>
      </div>
    </div>
  )
}
