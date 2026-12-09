import { useEffect, useState } from 'react'
import { ApiError, adminPin, api, type SettingsPatch } from '../api/client'
import type { Settings as S, SettingsTest, TelegramTest } from '../api/types'
import { DataKept, Pill } from '../components/Widgets'

const TOKENHUB = 'https://tokenhub.tencentmaas.com/v1'

export function Settings() {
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
      <div className="page">
        <div className="page-head">
          <h1>Settings</h1>
        </div>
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
        <DataKept defaultOpen />
      </div>
    )
  }

  const up = (p: Partial<S>) => setS({ ...s, ...p })

  const save = () => {
    setBusy('save')
    setMsg(null)
    // Telegram has its own form below, so its fields are not part of this save.
    const { api_key_set: _a, api_key_hint: _h, telegram_on: _o, telegram_token_set: _t, telegram_token_hint: _th, telegram_chat_id: _c, ...rest } = s
    void [_a, _h, _o, _t, _th, _c]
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
    <div className="page settings">
      <div className="page-head">
        <div>
          <div className="kicker">Settings</div>
          <h1>AI provider</h1>
          <p className="muted">Save before testing: the test uses the saved settings. One saved connection is used by everyone on this server.</p>
        </div>
      </div>

      <div className="card form">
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
          <input className="input mono" value={s.base_url} onChange={(e) => up({ base_url: e.target.value })} spellCheck={false} />
        </label>
        <label>
          API key
          <input className="input mono" type="password" autoComplete="new-password" value={key} placeholder={s.api_key_set ? 'Leave empty to keep the saved key' : 'Paste key'} onChange={(e) => setKey(e.target.value)} />
          <span className="hint">{s.api_key_set ? `Key saved · ${s.api_key_hint}` : 'No key saved'}</span>
        </label>
        <div className="two">
          <label>
            Fast model
            <input className="input mono" value={s.fast_model} placeholder="hy4-flash" list="model-choices" onChange={(e) => up({ fast_model: e.target.value })} />
          </label>
          <label>
            Deep model
            <input className="input mono" value={s.deep_model} placeholder="hy4" list="model-choices" onChange={(e) => up({ deep_model: e.target.value })} />
          </label>
        </div>
        <datalist id="model-choices">
          <option value="hy4-flash">Tencent HY4 Flash (TokenHub)</option>
          <option value="gemini-4-hydrogen">Gemini 4 Hydrogen (base URL https://generativelanguage.googleapis.com/v1beta/openai)</option>
          <option value="deepseek-flash">DeepSeek V4.1 Flash (base URL https://api.deepseek.com)</option>
          <option value="hy4">Tencent HY4 (TokenHub)</option>
        </datalist>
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

      <TelegramCard s={s} onSaved={setS} />

      <DataKept defaultOpen />
    </div>
  )
}

// Optional floor alerts. Off unless both a bot token and a chat id are saved (or set in the server environment).
function TelegramCard({ s, onSaved }: { s: S; onSaved: (v: S) => void }) {
  const [token, setToken] = useState('')
  const [chat, setChat] = useState(s.telegram_chat_id)
  const [busy, setBusy] = useState<'save' | 'off' | 'test' | null>(null)
  const [err, setErr] = useState<string | null>(null)
  const [msg, setMsg] = useState<string | null>(null)
  const [test, setTest] = useState<TelegramTest | null>(null)

  const run = (kind: 'save' | 'off', patch: SettingsPatch) => {
    setBusy(kind)
    setErr(null)
    setMsg(null)
    api
      .saveSettings(patch)
      .then((v) => {
        onSaved(v)
        setToken('')
        setChat(v.telegram_chat_id)
        setMsg(kind === 'off' ? 'Token removed' : 'Saved')
      })
      .catch((e: Error) => setErr(e.message))
      .finally(() => setBusy(null))
  }
  const runTest = () => {
    setBusy('test')
    setTest(null)
    api
      .testTelegram()
      .then(setTest)
      .catch((e: Error) => setErr(e.message))
      .finally(() => setBusy(null))
  }

  return (
    <div className="card form">
      <div className="row">
        <h2>Telegram floor alerts</h2>
        <Pill tone={s.telegram_on ? 'green' : 'neutral'}>{s.telegram_on ? 'On' : 'Off'}</Pill>
      </div>
      <p className="muted">
        Optional. When on, a dispatch and floor alerts (blockage, stale counts, cleared) send a short text to one chat. Counts and times only; no video or images.
      </p>
      <label>
        Bot token
        <input className="input mono" type="password" autoComplete="new-password" value={token} placeholder={s.telegram_token_set ? 'Leave empty to keep the saved token' : '123456789:AA…'} onChange={(e) => setToken(e.target.value)} />
        <span className="hint">{s.telegram_token_set ? `Token saved · ${s.telegram_token_hint}` : 'No token saved'}</span>
      </label>
      <label>
        Chat ID
        <input className="input mono" inputMode="numeric" value={chat} placeholder="-1001234567890" onChange={(e) => setChat(e.target.value)} spellCheck={false} />
      </label>
      <div className="actions">
        <button type="button" className="btn primary" disabled={busy !== null} onClick={() => run('save', { telegram_chat_id: chat.trim(), ...(token.trim() ? { telegram_token: token.trim() } : {}) })}>
          {busy === 'save' ? 'Saving' : 'Save'}
        </button>
        <button type="button" className="btn" disabled={busy !== null || !s.telegram_on} onClick={runTest}>
          {busy === 'test' ? 'Sending' : 'Send test'}
        </button>
        <button type="button" className="btn" disabled={busy !== null || !s.telegram_token_set} onClick={() => run('off', { clear_telegram_token: true })}>
          Remove token
        </button>
        {msg && <span className="muted mono">{msg}</span>}
      </div>
      {test && (
        <div className={`check ${test.ok ? 'ok' : 'red'}`}>
          <Pill tone={test.ok ? 'green' : 'red'}>{test.ok ? 'Sent' : 'Failed'}</Pill> {test.message}
        </div>
      )}
      {err && <div className="err">{err}</div>}
    </div>
  )
}
