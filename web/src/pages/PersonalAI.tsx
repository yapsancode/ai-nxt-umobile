import { useEffect, useRef, useState, type FormEvent } from 'react'
import { api, personalAI } from '../api/client'
import type { ProviderPreset } from '../api/types'

export function PersonalAI() {
  const [active, setActive] = useState(personalAI.current)
  const [presets, setPresets] = useState<ProviderPreset[]>([])
  const [provider, setProvider] = useState('')
  const [base, setBase] = useState('')
  const [model, setModel] = useState('')
  const [key, setKey] = useState('')
  const [busy, setBusy] = useState(false)
  const [error, setError] = useState('')
  const mounted = useRef(false)

  useEffect(() => {
    mounted.current = true
    api.providers().then((items) => {
      if (mounted.current) setPresets(items)
    }).catch((e: Error) => {
      if (mounted.current) setError(e.message)
    })
    return () => { mounted.current = false }
  }, [])

  function choose(value: string) {
    const preset = presets.find((p) => p.base_url === value)
    setProvider(value)
    setBase(preset?.base_url ?? '')
    setModel(preset?.model ?? '')
    setKey('')
    setError('')
  }

  async function connect(e: FormEvent) {
    e.preventDefault()
    const connection = { base_url: base.trim(), model: model.trim(), api_key: key.trim() }
    setBusy(true)
    setError('')
    try {
      const result = await api.testPersonal(connection)
      if (!mounted.current) return
      if (result.ok) {
        personalAI.set(connection)
        setActive(connection)
        setKey('')
      } else {
        setError(result.message)
      }
    } catch (e) {
      if (mounted.current) setError(e instanceof Error ? e.message : 'Connection failed')
    } finally {
      if (mounted.current) setBusy(false)
    }
  }

  if (!window.isSecureContext) return (
    <div className="card form"><h2>My AI connection</h2><p>Open Flowline over HTTPS or on localhost to enter a personal key.</p></div>
  )

  if (active) return (
    <div className="card form">
      <h2>My AI connection</h2>
      <p role="status"><strong>{active.model}</strong> is connected for this tab.</p>
      <span className="hint mono">{active.base_url}</span>
      <div className="actions">
        <button className="btn" onClick={() => { personalAI.set(null); setActive(null); choose('') }}>
          Disconnect and use host settings
        </button>
      </div>
    </div>
  )

  return (
    <form className="card form" onSubmit={connect}>
      <h2>My AI connection</h2>
      <p className="muted">Use your own provider for advice and the Telegram tasks you send. The Flowline host forwards your key for these requests. Refreshing or leaving clears it.</p>
      <label>
        Provider
        <select className="input" value={provider} required disabled={busy} onChange={(e) => choose(e.target.value)}>
          <option value="" disabled>Choose a provider</option>
          {presets.map((p) => <option key={p.base_url} value={p.base_url}>{p.name}</option>)}
          <option value="custom">Custom OpenAI-compatible</option>
        </select>
      </label>
      {provider && (
        <>
          {provider === 'custom' && (
            <label>
              Base URL
              <input className="input mono" type="url" required disabled={busy} value={base} onChange={(e) => { setBase(e.target.value); setKey('') }} />
              <span className="hint">Use the endpoint configured by your Flowline host.</span>
            </label>
          )}
          <label>
            Model ID
            <input className="input mono" required disabled={busy} value={model} maxLength={180} spellCheck={false} onChange={(e) => setModel(e.target.value)} />
          </label>
          <label>
            Your API key
            <input className="input mono" type="password" autoComplete="off" required disabled={busy} value={key} onChange={(e) => setKey(e.target.value)} />
          </label>
          <div className="actions"><button className="btn primary" disabled={busy}>{busy ? 'Testing…' : 'Test and connect'}</button></div>
        </>
      )}
      {error && <div className="err" role="alert">{error}</div>}
    </form>
  )
}
