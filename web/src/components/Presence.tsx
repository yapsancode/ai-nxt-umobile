import { useEffect, useMemo, useRef, useState } from 'react'
import qrcode from 'qrcode-generator'
import type { Device, Me } from '../api/types'
import { Pill } from './Widgets'

/** Close a popover on outside press or Escape. */
function useDismiss(open: boolean, close: () => void) {
  const box = useRef<HTMLDivElement | null>(null)
  useEffect(() => {
    if (!open) return
    const down = (e: PointerEvent) => {
      if (box.current && !box.current.contains(e.target as Node)) close()
    }
    const key = (e: KeyboardEvent) => e.key === 'Escape' && close()
    document.addEventListener('pointerdown', down)
    document.addEventListener('keydown', key)
    return () => {
      document.removeEventListener('pointerdown', down)
      document.removeEventListener('keydown', key)
    }
  }, [open, close])
  return box
}

const sinceText = (iso: string) => {
  const d = new Date(iso)
  return Number.isNaN(d.getTime()) ? '–' : d.toLocaleTimeString([], { hour: '2-digit', minute: '2-digit' })
}

function Devices({ devices }: { devices: Device[] }) {
  const [open, setOpen] = useState(false)
  const box = useDismiss(open, () => setOpen(false))
  return (
    <div className="demo" ref={box}>
      <button type="button" className={`btn small ${open ? 'on' : ''}`} onClick={() => setOpen(!open)} aria-expanded={open} aria-haspopup="dialog">
        Devices
        <span className="mono">{devices.length}<span className="conn-long"> connected</span></span>
      </button>
      {open && (
        <div className="demo-pop pop-narrow" role="dialog" aria-label="Connected devices">
          <div className="lab-title">Connected devices</div>
          {devices.length === 0 ? (
            <div className="muted small">Nobody is connected yet.</div>
          ) : (
            <ul className="dev-list">
              {devices.map((d, i) => (
                <li key={`${d.name}-${d.since}-${i}`}>
                  <b>{d.name}</b>
                  <span className="muted small">{d.role === 'manager' ? 'Manager' : 'Floor staff'}</span>
                  <span className="mono muted small">since {sinceText(d.since)}</span>
                </li>
              ))}
            </ul>
          )}
        </div>
      )}
    </div>
  )
}

export function QR({ text, label = 'QR code for the invite link' }: { text: string; label?: string }) {
  const svg = useMemo(() => {
    const q = qrcode(0, 'M')
    q.addData(text)
    q.make()
    return q.createSvgTag({ cellSize: 4, margin: 2, scalable: true })
  }, [text])
  // the SVG is generated locally from our own link; it carries no user markup
  return <div className="qr" role="img" aria-label={label} dangerouslySetInnerHTML={{ __html: svg }} />
}

function Invite({ room }: { room: string }) {
  const [open, setOpen] = useState(false)
  const box = useDismiss(open, () => setOpen(false))
  const link = `${window.location.origin}/?room=${room}`
  const [copied, setCopied] = useState(false)
  const copy = () => {
    void navigator.clipboard?.writeText(link).then(() => {
      setCopied(true)
      window.setTimeout(() => setCopied(false), 1500)
    })
  }
  return (
    <div className="demo" ref={box}>
      <button type="button" className={`btn small ${open ? 'on' : ''}`} onClick={() => setOpen(!open)} aria-expanded={open} aria-haspopup="dialog">
        Invite
      </button>
      {open && (
        <div className="demo-pop pop-narrow invite" role="dialog" aria-label="Invite the team">
          <div className="lab-title">Invite the team</div>
          <QR text={link} />
          <div className="muted small">Scan to join, or open the link and enter the code.</div>
          <div className="room-digits mono" aria-label={`Room code ${room.split('').join(' ')}`}>
            {room}
          </div>
          <div className="invite-link mono small">{link}</div>
          <button type="button" className="btn small" onClick={copy}>
            {copied ? 'Copied' : 'Copy link'}
          </button>
        </div>
      )}
    </div>
  )
}

/** Manager top-bar group: Connected · Room 4821, Devices, Invite. Renders nothing when the server is open. */
export function PresenceBar({ me, devices, onLeave }: { me: Me; devices: Device[]; onLeave: () => void }) {
  if (!me.room) return null
  return (
    <>
      <Pill tone="green" title={`Connected as ${me.name}`}>
        <span className="conn-long">Connected · </span>Room {me.room}
      </Pill>
      <Devices devices={devices} />
      <Invite room={me.room} />
      <button type="button" className="linkbtn small" onClick={onLeave}>
        Leave
      </button>
    </>
  )
}
