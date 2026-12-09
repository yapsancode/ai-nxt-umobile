import { useEffect, useState, type FormEvent } from 'react'
import { ApiError, adminPin, api, isSolo } from '../api/client'
import type { ProviderPreset, Settings as S, SettingsTest, TeamModels } from '../api/types'
import { DataKept, Pill } from '../components/Widgets'

export function Settings() {
  return (
    <div className="page settings">
      <div className="page-head"><h1>AI settings</h1></div>
      {isSolo() ? <p className="muted">Join a live Flowline session to use the team’s AI connection.</p> : <Connections />}
      <DataKept defaultOpen />
    </div>
  )
}

function Connections() {
  const [team, setTeam] = useState<TeamModels | null>(null)
  const [presets, setPresets] = useState<ProviderPreset[]>([])
  const [error, setError] = useState('')
  const [editing, setEditing] = useState(false)

  useEffect(() => {
    let mounted = true
    Promise.all([api.teamModels(), api.providers()]).then(([summary, options]) => {
      if (mounted) {
        setTeam(summary)
        setPresets(options)
        setEditing(summary.editable && !summary.telegram_model && !summary.recommendation_model)
      }
    }).catch((e: Error) => { if (mounted) setError(e.message) })
    return () => { mounted = false }
  }, [])

  if (error) return <p className="err" role="alert">{error}</p>
  if (!team) return <p className="muted">Loading team connection…</p>
  return (
    <section className="card form">
      <h2>Team AI connection</h2>
      <p className="muted">One saved key powers supervisor recommendations and briefings for the staff Telegram group.</p>
      {team.telegram_model === team.recommendation_model ? (
        <div><span className="hint">Current model</span><div className="mono">{team.telegram_model ?? 'Built-in advice and briefings'}</div></div>
      ) : (
        <div className="two">
          <div><span className="hint">Telegram briefings</span><div className="mono">{team.telegram_model ?? 'Built-in wording'}</div></div>
          <div><span className="hint">Supervisor recommendations</span><div className="mono">{team.recommendation_model ?? 'Built-in advice'}</div></div>
        </div>
      )}
      {team.editable && !editing && (
        <div className="actions">
          <button className="btn" type="button" onClick={() => setEditing(true)}>Configure team connection</button>
        </div>
      )}
      {editing && <TeamEditor presets={presets} onSaved={setTeam} />}
    </section>
  )
}

function TeamEditor({ presets, onSaved }: { presets: ProviderPreset[]; onSaved: (summary: TeamModels) => void }) {
  const [saved, setSaved] = useState<S | null>(null)
  const [draft, setDraft] = useState<S | null>(null)
  const [mode, setMode] = useState('')
  const [key, setKey] = useState('')
  const [pin, setPin] = useState(adminPin.get)
  const [locked, setLocked] = useState(false)
  const [error, setError] = useState('')
  const [message, setMessage] = useState('')
  const [testing, setTesting] = useState(false)
  const [busy, setBusy] = useState(false)
  const [test, setTest] = useState<SettingsTest | null>(null)
  const choices = presets.filter((p) => p.openrouter_model)
  const gateway = presets.find((p) => p.provider === 'openrouter')

  function accept(v: S) {
    setSaved(v)
    setDraft(v)
    const preset = v.engine === 'api' && v.fast_model === v.deep_model
      ? choices.find((p) => (p.base_url === v.base_url && p.model === v.fast_model)
        || (gateway?.base_url === v.base_url && p.openrouter_model === v.fast_model))
      : undefined
    // Preserve existing custom settings, including the original TokenHub models.
    const fresh = !v.api_key_set && v.provider === 'tokenhub' && v.engine === 'api'
      && v.fast_model === 'hy4-flash' && v.deep_model === 'hy4'
      && choices.some((p) => p.provider === 'tokenhub' && p.base_url === v.base_url)
    setMode(preset?.provider ?? (fresh ? '' : 'custom'))
    setLocked(false)
  }

  async function load() {
    setBusy(true)
    setError('')
    try {
      accept(await api.settings())
    } catch (e) {
      if (e instanceof ApiError && e.status === 403) setLocked(true)
      setError(e instanceof Error ? e.message : 'Could not load team settings')
    } finally {
      setBusy(false)
    }
  }

  useEffect(() => { void load() }, [])

  if (locked) return (
    <form className="form" onSubmit={(e) => { e.preventDefault(); adminPin.set(pin.trim()); void load() }}>
      <label>Host PIN<input className="input" type="password" autoComplete="off" value={pin} onChange={(e) => setPin(e.target.value)} /></label>
      <div className="actions"><button className="btn" disabled={busy}>Unlock team settings</button></div>
      {error && <div className="err" role="alert">{error}</div>}
    </form>
  )
  if (!draft || !saved) return <p className={error ? 'err' : 'muted'}>{error || 'Loading settings…'}</p>
  const s = draft
  const keySaved = saved.api_key_set && saved.base_url === s.base_url.trim().replace(/\/+$/, '')
  const dirty = s !== saved || key.trim() !== ''
  const canTest = s.engine !== 'off' && (keySaved || Boolean(key.trim()))
  const saveOnly = mode === 'custom' && !canTest
  const submitLabel = saveOnly ? 'Save for team' : keySaved && !dirty ? 'Test connection' : 'Save and test'

  function change(patch: Partial<S>) {
    setDraft({ ...s, ...patch })
    setMessage('')
    setError('')
    setTest(null)
  }

  function select(value: string, viaGateway = s.base_url === gateway?.base_url) {
    setMode(value)
    const preset = choices.find((p) => p.provider === value)
    if (preset) {
      const endpoint = viaGateway && gateway ? gateway : preset
      const model = viaGateway && gateway ? preset.openrouter_model! : preset.model
      if (s.base_url !== endpoint.base_url) setKey('')
      change({ provider: endpoint.provider, base_url: endpoint.base_url, fast_model: model, deep_model: model, engine: 'api' })
    } else {
      change({ provider: 'custom' })
    }
  }

  async function save(e: FormEvent) {
    e.preventDefault()
    setBusy(true)
    setError('')
    setMessage('')
    setTest(null)
    try {
      if (dirty) {
        const v = await api.saveSettings({
          provider: s.provider, base_url: s.base_url, fast_model: s.fast_model, deep_model: s.deep_model,
          engine: s.engine, codebuddy_cmd: s.codebuddy_cmd, timeout_s: s.timeout_s, api_key: key.trim() || undefined,
        })
        accept(v)
        setKey('')
        setMessage('Saved for the team.')
        onSaved(await api.teamModels())
      }
      if (canTest) {
        setTesting(true)
        setTest(await api.testSettings())
      }
    } catch (e) {
      setError(e instanceof Error ? e.message : 'Could not finish setting up the team connection')
    } finally {
      setTesting(false)
      setBusy(false)
    }
  }

  return (
    <form className="form" onSubmit={save}>
      <label>Team model
        <select className="input" value={mode} required disabled={busy} onChange={(e) => select(e.target.value)}>
          <option value="" disabled>Choose a model</option>
          {choices.map((p) => <option key={p.provider} value={p.provider}>{p.name}</option>)}
          <option value="custom">Custom configuration</option>
        </select>
      </label>
      {mode && mode !== 'custom' && (
        <label>API key issuer
          <select className="input" value={s.base_url === gateway?.base_url ? 'openrouter' : 'direct'} disabled={busy} onChange={(e) => select(mode, e.target.value === 'openrouter')}>
            <option value="direct">Model provider (direct)</option>
            {gateway && <option value="openrouter">OpenRouter (one key for all three models)</option>}
          </select>
        </label>
      )}
      {mode === 'custom' && (
        <>
          <label>Provider base URL<input className="input mono" type="url" value={s.base_url} required disabled={busy} onChange={(e) => { setKey(''); change({ base_url: e.target.value }) }} /></label>
          <div className="two">
            <label>Telegram model ID<input className="input mono" value={s.fast_model} required disabled={busy} onChange={(e) => change({ fast_model: e.target.value })} /></label>
            <label>Recommendation model ID<input className="input mono" value={s.deep_model} required disabled={busy} onChange={(e) => change({ deep_model: e.target.value })} /></label>
          </div>
          <label>Recommendation engine
            <select className="input" value={s.engine} disabled={busy} onChange={(e) => change({ engine: e.target.value as S['engine'] })}>
              <option value="api">Direct API</option><option value="codebuddy">CodeBuddy CLI</option><option value="off">Off</option>
            </select>
          </label>
          {s.engine === 'codebuddy' && <label>CodeBuddy command<input className="input mono" value={s.codebuddy_cmd} required disabled={busy} onChange={(e) => change({ codebuddy_cmd: e.target.value })} /></label>}
          <label>Recommendation timeout (seconds)<input className="input mono" type="number" min={1} max={120} value={s.timeout_s} required disabled={busy} onChange={(e) => change({ timeout_s: Number(e.target.value) })} /></label>
        </>
      )}
      <label>Team API key
        <input className="input mono" type="password" autoComplete="new-password" disabled={busy || !window.isSecureContext}
          required={mode !== 'custom' && !keySaved} value={key} placeholder={keySaved ? 'Leave blank to keep the saved key' : 'Enter a key from the selected provider'}
          onChange={(e) => { setKey(e.target.value); setMessage(''); setError(''); setTest(null) }} />
        <span className="hint">{!window.isSecureContext ? 'Open Flowline over HTTPS or localhost to enter a key.' : keySaved ? `Saved on the host · ${saved.api_key_hint}` : 'The team shares this provider’s quota.'}</span>
      </label>
      <div className="actions">
        <button className="btn primary" disabled={busy || !mode || (!dirty && !canTest) || (mode !== 'custom' && !keySaved && !key.trim())}>
          {busy ? (testing ? 'Testing…' : 'Saving…') : submitLabel}
        </button>
      </div>
      {message && <p className="muted" role="status">{message}</p>}
      {testing && <p className="muted" role="status">Waiting for {s.fast_model} to reply (up to {Math.max(60, s.timeout_s)} seconds)…</p>}
      {test && <div role="status" className={`check ${test.ok ? 'ok' : 'red'}`}><Pill tone={test.ok ? 'green' : 'red'}>{test.ok ? 'Connected' : 'Failed'}</Pill> {test.message}</div>}
      {error && <p className="err" role="alert">{error}</p>}
    </form>
  )
}
