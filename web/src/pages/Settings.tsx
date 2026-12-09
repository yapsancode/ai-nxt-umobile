import { useEffect, useState } from 'react'
import { ApiError, adminPin, api, isSolo, type SettingsPatch } from '../api/client'
import type { Settings as S, SettingsTest } from '../api/types'
import { DataKept, Pill } from '../components/Widgets'
import { PersonalAI } from './PersonalAI'

const TOKENHUB = 'https://tokenhub.tencentmaas.com/v1'

export function Settings() {
  return (
    <div className="page settings">
      <div className="page-head"><h1>AI settings</h1></div>
      {isSolo() ? <p className="muted">Join a live Flowline session to connect an AI provider.</p> : (
        <>
          <PersonalAI />
          <details className="card">
            <summary>Shared host settings</summary>
            <HostSettings />
          </details>
        </>
      )}
      <DataKept defaultOpen />
    </div>
  )
}

function HostSettings() {
  const [s, setS] = useState<S | null>(null)
  const [key, setKey] = useState('')
  const [err, setErr] = useState<string | null>(null)
  const [msg, setMsg] = useState<string | null>(null)
  const [test, setTest] = useState<SettingsTest | null>(null)
  const [busy, setBusy] = useState<'save' | 'test' | null>(null)

  const [pin, setPin] = useState(adminPin.get())
  const [needPin, setNeedPin] = useState(false)

  const load = () => {
    api
      .settings()
      .then((v) => {
        setS(v)
        setNeedPin(false)
        setErr(null)
      })
      .catch((e: Error) => {
        setErr(e.message)
        if (e instanceof ApiError && e.status === 403) setNeedPin(true)
      })
  }

  useEffect(load, [])

  // PIN lives in this tab's sessionStorage only
  const applyPin = () => {
    adminPin.set(pin.trim())
    load()
  }

  if (!s) {
    return (
      <div>
        {needPin ? (
          <div className="card form">
            <label>
              Admin PIN
              <input className="input mono" type="password" inputMode="numeric" autoComplete="off" value={pin} onChange={(e) => setPin(e.target.value)} onKeyDown={(e) => e.key === 'Enter' && applyPin()} />
              <span className="hint">Settings are locked on a shared demo. The host knows the PIN. It stays in this tab only.</span>
            </label>
            <div className="actions">
              <button type="button" className="btn primary" onClick={applyPin}>
                Unlock
              </button>
            </div>
            {err && <div className="err">{err}</div>}
          </div>
        ) : err ? (
          <div className="err">{err}</div>
        ) : (
          <div className="card empty">Loading</div>
        )}
      </div>
    )
  }

  const up = (p: Partial<S>) => setS({ ...s, ...p })

  const save = () => {
    setBusy('save')
    setMsg(null)
    const { api_key_set: _a, api_key_hint: _h, ...rest } = s
    void _a
    void _h
    const body: SettingsPatch = { ...rest }
    if (key.trim()) body.api_key = key.trim()
    api
      .saveSettings(body)
      .then((v) => {
        setS(v)
        setKey('')
        setErr(null)
        setMsg('Saved')
      })
      .catch((e: Error) => setErr(e.message))
      .finally(() => setBusy(null))
  }

  const runTest = () => {
    setBusy('test')
    setTest(null)
    api
      .testSettings()
      .then((t) => {
        setTest(t)
        setErr(null)
      })
      .catch((e: Error) => setErr(e.message))
      .finally(() => setBusy(null))
  }

  return (
      <div className="form">
        <p className="muted">These settings apply to managers using the shared connection.</p>
        <label>
          Admin PIN (only on a shared demo)
          <input className="input mono" type="password" inputMode="numeric" autoComplete="off" value={pin} placeholder="Only needed when the host set one" onChange={(e) => { setPin(e.target.value); adminPin.set(e.target.value.trim()) }} />
        </label>
        <label>
          Provider
          <select
            className="input"
            value={s.provider}
            onChange={(e) => {
              const provider = e.target.value as S['provider']
              setKey('')
              up(provider === 'tokenhub' ? { provider, base_url: TOKENHUB } : { provider })
            }}
          >
            <option value="tokenhub">Tencent TokenHub</option>
            <option value="workbuddy">WorkBuddy</option>
            <option value="custom">Custom OpenAI-compatible</option>
          </select>
        </label>
        <label>
          Base URL
          <input className="input mono" value={s.base_url} onChange={(e) => { setKey(''); up({ base_url: e.target.value }) }} spellCheck={false} />
        </label>
        <label>
          API key
          <input className="input mono" type="password" autoComplete="new-password" value={key} placeholder={s.api_key_set ? 'Leave empty to keep the saved key' : 'Paste key'} onChange={(e) => setKey(e.target.value)} />
          <span className="hint">{s.api_key_set ? `Saved key · ${s.api_key_hint}. Enter a new key when changing endpoints.` : 'No key saved'}</span>
        </label>
        <div className="two">
          <label>
            Fast model
            <input className="input mono" value={s.fast_model} placeholder="hy4-flash" onChange={(e) => up({ fast_model: e.target.value })} />
          </label>
          <label>
            Deep model
            <input className="input mono" value={s.deep_model} placeholder="hy4" onChange={(e) => up({ deep_model: e.target.value })} />
          </label>
        </div>
        <fieldset>
          <legend>Recommendation engine</legend>
          {(
            [
              ['api', 'Direct API'],
              ['codebuddy', 'CodeBuddy CLI'],
              ['off', 'Off: simulator only'],
            ] as [S['engine'], string][]
          ).map(([v, t]) => (
            <label key={v} className="radio">
              <input type="radio" name="engine" checked={s.engine === v} onChange={() => up({ engine: v })} />
              {t}
            </label>
          ))}
        </fieldset>
        <div className="two">
          <label>
            CodeBuddy command
            <input className="input mono" value={s.codebuddy_cmd} onChange={(e) => up({ codebuddy_cmd: e.target.value })} spellCheck={false} />
          </label>
          <label>
            Timeout (s)
            <input className="input mono" type="number" min={1} max={300} value={s.timeout_s} onChange={(e) => up({ timeout_s: Number(e.target.value) })} />
          </label>
        </div>
        <div className="actions">
          <button type="button" className="btn primary" onClick={save} disabled={busy !== null}>
            {busy === 'save' ? 'Saving' : 'Save'}
          </button>
          <button type="button" className="btn" onClick={runTest} disabled={busy !== null}>
            {busy === 'test' ? 'Testing' : 'Test connection'}
          </button>
          {msg && <span className="muted mono">{msg}</span>}
        </div>
        {test && (
          <div className={`check ${test.ok ? 'ok' : 'red'}`}>
            <Pill tone={test.ok ? 'green' : 'red'}>{test.ok ? 'OK' : 'Failed'}</Pill> <span className="mono">{test.latency_ms} ms · {test.model}</span>
            <div>{test.message}</div>
          </div>
        )}
        {err && <div className="err">{err}</div>}
      </div>

  )
}
