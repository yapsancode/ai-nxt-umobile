import { useEffect, useState } from 'react'
import { api } from '../../api/client'
import { QR } from '../Presence'

/**
 * The join link as a QR code, drawn here (no outside service). The server's /api/join-qr gives the
 * link; without it we build it from this page's address and the room code.
 */
export function JoinQr({ room }: { room: string | null }) {
  const own = `${window.location.origin}${window.location.pathname}${room ? `?room=${room}` : ''}`
  const [url, setUrl] = useState(own)
  const [copied, setCopied] = useState(false)

  useEffect(() => {
    let dead = false
    api
      .joinQr()
      .then((r) => !dead && r?.url && setUrl(r.url))
      .catch(() => undefined)
    return () => {
      dead = true
    }
  }, [])

  const copy = () => {
    void navigator.clipboard?.writeText(url).then(() => {
      setCopied(true)
      window.setTimeout(() => setCopied(false), 1500)
    })
  }

  return (
    <div className="joinqr">
      <QR text={url} />
      <div className="joinqr-side">
        <div className="muted small">Scan with a phone to join the team. No app to install.</div>
        {room && (
          <div className="room-digits mono" aria-label={`Room code ${room.split('').join(' ')}`}>
            {room}
          </div>
        )}
        <div className="invite-link mono small">{url}</div>
        <button type="button" className="btn small" onClick={copy}>
          {copied ? 'Copied' : 'Copy link'}
        </button>
      </div>
    </div>
  )
}
