// What sits on top of the floor when the Network layer is on: the 'simulated' badge and the device card.
// Plain words, text only, opens on tap (or mouse hover), closes on a tap elsewhere or Esc.
import { useEffect, useState, type ReactNode } from 'react'
import { LinkPanel } from '../LinkPanel'
import { selectDevice, useSelected } from './netStore'
import { stateWord, type NetModel } from './netModel'

const Tag = ({ real }: { real: boolean }) => <span className={`tag ${real ? 'real' : 'sim'}`}>{real ? 'REAL' : 'SIMULATED'}</span>
const Row = ({ k, children }: { k: string; children: ReactNode }) => (
  <div className="nc-row">
    <span className="nc-k">{k}</span>
    <span className="nc-v">{children}</span>
  </div>
)
const SUMMARY = '__summary'
const LINK_WORD = { ethernet: 'wired (Ethernet, PoE)', '5g': '5G (cellular)', wifi: 'Wi-Fi' } as const

export function NetworkOverlay({ m }: { m: NetModel }) {
  const sel = useSelected()
  const [details, setDetails] = useState(false)
  useEffect(() => {
    if (!sel) return
    const down = (e: PointerEvent) => {
      const t = e.target as Element | null
      if (t?.closest('.net-card, [data-net-hit]')) return
      selectDevice(null)
    }
    const key = (e: KeyboardEvent) => e.key === 'Escape' && selectDevice(null)
    document.addEventListener('pointerdown', down)
    document.addEventListener('keydown', key)
    return () => {
      document.removeEventListener('pointerdown', down)
      document.removeEventListener('keydown', key)
    }
  }, [sel])
  useEffect(() => setDetails(false), [sel])

  const l = m.frame.link
  const sug = m.suggested ? <Row k="Position">Suggested position: the floor has no network data yet.</Row> : null
  let title = ''
  let body: ReactNode = null
  const cam = m.cams.find((c) => c.dev.id === sel)
  const phone = m.phones.find((p) => p.dev.id === sel)
  const other = m.others.find((o) => o.id === sel)
  if (cam) {
    title = `${cam.dev.label} · ${LINK_WORD[cam.dev.link ?? 'ethernet']}`
    body = (
      <>
        <Row k="Status">
          {cam.problem ? `No frames for ${Math.round(cam.staleS)} s · zones marked uncertain` : `Sending counts · last ${cam.freshS.toFixed(1)} s ago`} <span className="muted">(from the live stream)</span>
        </Row>
        <Row k="Sees">{cam.zoneNames.join(', ') || 'no zone'}</Row>
        <Row k="Mount">Fixed, about 2.8 m up (ceiling or high on the wall).</Row>
        <Row k="Privacy">Video stays on the edge box.</Row>
        {cam.dev.note && <Row k="Note">{cam.dev.note}</Row>}
        <Row k="Source">
          The camera feed is simulated in this demo. <Tag real={false} />
        </Row>
      </>
    )
  } else if (sel === m.hub.id) {
    const n = m.cams.length
    title = m.hub.label
    body = (
      <>
        <Row k="Sends">Counts only, about 0.9 KB/s per camera (estimated){n > 1 ? `, ${n} cameras` : ''}.</Row>
        <Row k="Privacy">No video leaves. Cameras reach it over wired Ethernet (PoE).</Row>
        <Row k="Uplink">{m.uplink === 'wired' ? 'Wired shop broadband.' : m.uplink === '5g' ? '5G router (no wired line here).' : 'Wired shop broadband, with a 5G backup that takes over if it goes down.'}</Row>
        {m.hub.note && <Row k="Note">{m.hub.note}</Row>}
        {sug}
        <Row k="Source">
          Modelled in this demo. <Tag real={false} />
        </Row>
      </>
    )
  } else if (m.router && sel === m.router.id) {
    const backup = m.uplink === 'wired+5g_backup'
    title = m.router.label
    body = (
      <>
        <Row k="Role">{backup ? '5G backup: idle until the wired line is down.' : 'Carries the counts to the Flowline server over 5G, around the venue Wi-Fi.'}</Row>
        <Row k="Link">
          {m.wifi ? 'Crowded Wi-Fi (simulated)' : '5G'} · {l.latency_ms} ms · dropped {l.dropped_pct.toFixed(1)} % · frame age {l.frame_age_s.toFixed(1)} s <Tag real={false} />
        </Row>
        <Row k="Plan">U Mobile ULTRA5G Reserve: priority, not guaranteed.</Row>
        {m.wifi && <Row k="Effect">Data arrives late, so Flowline shows its age instead of guessing.</Row>}
        {m.router.note && <Row k="Note">{m.router.note}</Row>}
        {sug}
        <button type="button" className="btn small" onClick={() => setDetails(!details)} aria-expanded={details}>
          {details ? 'Hide details' : 'Details'}
        </button>
        {details && (
          <div className="net-linkpanel">
            <LinkPanel frame={m.frame} />
          </div>
        )}
      </>
    )
  } else if (other) {
    title = other.label
    body = (
      <>
        <Row k="Status">{other.link === 'wifi' && m.wifi ? 'Crowded Wi-Fi: data arrives late' : 'Connected'} <span className="muted">(simulated)</span></Row>
        <Row k="Link">{LINK_WORD[other.link ?? 'ethernet']}</Row>
        {other.note && <Row k="Note">{other.note}</Row>}
        <Row k="Source">
          Modelled in this demo. <Tag real={false} />
        </Row>
      </>
    )
  } else if (phone) {
    const t = phone.task
    title = `Phone · ${phone.member.name}`
    body = (
      <>
        <Row k="Place">{phone.member.location?.label ?? 'chosen on the phone'}</Row>
        <Row k="Last task">{t ? `${t.title} · ${stateWord(t)}` : 'none yet'}</Row>
        <Row k="Link">
          On 5G (cellular), not the venue Wi-Fi. Simulated here; the round trip is measured on the staff phone page. <Tag real={false} />
        </Row>
      </>
    )
  } else if (sel === SUMMARY) {
    title = 'Network'
    body = (
      <>
        <Row k="Setup">{m.summary}</Row>
        <Row k="Uplink">{m.uplinkLabel}</Row>
        {m.detail && <Row k="Why">{m.detail}</Row>}
        {!m.detail && <Row k="Uplink">{m.uplink === 'wired' ? 'Wired shop broadband.' : m.uplink === '5g' ? '5G router (no wired line here).' : 'Wired shop broadband, with a 5G backup that takes over if it goes down.'}</Row>}
        <Row k="Privacy">Counts only leave the building: no video, no images.</Row>
        <Row k="Source">
          The devices and links are modelled in this demo. <Tag real={false} />
        </Row>
      </>
    )
  } else if (m.counter && sel === m.counter.id) {
    title = m.counter.label
    body = (
      <>
        <Row k="Why">A pop-up has no wired network, so this counter connects over 5G.</Row>
        <Row k="Source">
          Modelled in this demo. <Tag real={false} />
        </Row>
      </>
    )
  }
  return (
    <>
      <button type="button" data-net-hit className="net-badge" aria-expanded={sel === SUMMARY} onClick={() => selectDevice(sel === SUMMARY ? null : SUMMARY)}>
        <span className="nb-txt">Network · {m.summary}</span>
        <span className="tag sim">simulated</span>
      </button>
      {title && (
        <div className="net-card" role="dialog" aria-label={title}>
          <div className="nc-head">
            <b>{title}</b>
            <button type="button" className="nc-x" onClick={() => selectDevice(null)} aria-label="Close">
              ×
            </button>
          </div>
          {body}
        </div>
      )}
    </>
  )
}
