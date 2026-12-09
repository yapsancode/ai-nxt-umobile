// The Network layer in the 3D scene: small calm meshes (mast, cabinet, router, phone stands), thin flat
// lines on the floor, a pulse that travels the active uplink. Tap targets are DOM buttons (NetworkHits3D)
// that follow the devices on screen, so taps work on a tablet and are not hurt by the drag-to-orbit handler.
import { useMemo, type MutableRefObject, type ReactNode } from 'react'
import { useFrame } from '@react-three/fiber/legacy'
import * as THREE from 'three'
import type { Pt } from '../../api/types'
import { useTheme } from '../../theme'
import { along, pieces } from './netGeometry'
import { placeLabels, type Dot, type LabelReq, type Rect } from './netLabels'
import { toneColour, type NetDevice, type NetModel } from './netModel'
import { selectDevice, useSelected, usePulse } from './netStore'

const Y = 0.07
const GREY = '#8C8C85'
const DARK = '#2A2A28'

/** One flat strip from a to b on the floor (plan metres). */
function Strip({ a, b, w, color, opacity = 0.9 }: { a: Pt; b: Pt; w: number; color: string; opacity?: number }) {
  const len = Math.hypot(b[0] - a[0], b[1] - a[1])
  if (len < 0.01) return null
  return (
    <mesh position={[(a[0] + b[0]) / 2, Y, (a[1] + b[1]) / 2]} rotation={[-Math.PI / 2, 0, -Math.atan2(b[1] - a[1], b[0] - a[0])]} renderOrder={7}>
      <planeGeometry args={[len, w]} />
      <meshBasicMaterial color={color} transparent opacity={opacity} depthWrite={false} />
    </mesh>
  )
}
function Line({ a, b, color, on, off, w = 0.07, opacity }: { a: Pt; b: Pt; color: string; on?: number; off?: number; w?: number; opacity?: number }) {
  if (on === undefined || off === undefined) return <Strip a={a} b={b} w={w} color={color} opacity={opacity} />
  return (
    <>
      {pieces(a, b, on, off).map((s, i) => (
        <Strip key={i} a={s[0]} b={s[1]} w={w} color={color} opacity={opacity} />
      ))}
    </>
  )
}

function Wedge({ pts, color }: { pts: Pt[]; color: string }) {
  const fill = useMemo(() => {
    const g = new THREE.BufferGeometry()
    const v: number[] = []
    for (let i = 1; i < pts.length - 1; i++) v.push(pts[0][0], 0.03, pts[0][1], pts[i][0], 0.03, pts[i][1], pts[i + 1][0], 0.03, pts[i + 1][1])
    g.setAttribute('position', new THREE.Float32BufferAttribute(v, 3))
    return g
  }, [pts])
  const edge = useMemo(() => new THREE.BufferGeometry().setFromPoints(pts.map((p) => new THREE.Vector3(p[0], 0.035, p[1]))), [pts])
  return (
    <>
      <mesh geometry={fill} renderOrder={4}>
        <meshBasicMaterial color={color} transparent opacity={0.08} depthWrite={false} side={THREE.DoubleSide} />
      </mesh>
      <lineLoop geometry={edge} renderOrder={4}>
        <lineBasicMaterial color={color} transparent opacity={0.4} />
      </lineLoop>
    </>
  )
}

/** Fixed camera: mounted at about 2.8 m (ceiling / high on the wall) on a short bracket. */
function Camera({ d, dirDeg, color }: { d: NetDevice; dirDeg: number; color: string }) {
  return (
    <group position={[d.pos[0], 0, d.pos[1]]}>
      <mesh position={[0, 1.4, 0]}>
        <cylinderGeometry args={[0.03, 0.03, 2.8, 8]} />
        <meshStandardMaterial color={GREY} roughness={0.7} />
      </mesh>
      <group position={[0, 2.8, 0]} rotation={[0, -(dirDeg * Math.PI) / 180, 0]}>
        <mesh position={[0.14, 0, 0]}>
          <boxGeometry args={[0.38, 0.17, 0.17]} />
          <meshStandardMaterial color={DARK} roughness={0.6} />
        </mesh>
        <mesh position={[0.34, 0, 0]}>
          <boxGeometry args={[0.04, 0.11, 0.11]} />
          <meshBasicMaterial color={color} />
        </mesh>
      </group>
    </group>
  )
}

function Stand({ at, h, children }: { at: Pt; h: number; children: ReactNode }) {
  return (
    <group position={[at[0], 0, at[1]]}>
      <mesh position={[0, h / 2, 0]}>
        <cylinderGeometry args={[0.02, 0.02, h, 6]} />
        <meshStandardMaterial color={GREY} roughness={0.7} />
      </mesh>
      {children}
    </group>
  )
}

function Ring({ at, r, color }: { at: Pt; r: number; color: string }) {
  return (
    <mesh position={[at[0], 0.05, at[1]]} rotation={[-Math.PI / 2, 0, 0]} renderOrder={6}>
      <ringGeometry args={[r * 0.82, r, 28]} />
      <meshBasicMaterial color={color} transparent opacity={0.8} depthWrite={false} />
    </mesh>
  )
}

export function NetworkLayer3D({ m, rootRef }: { m: NetModel; rootRef: MutableRefObject<HTMLElement | null> }) {
  const { palette: P } = useTheme()
  const sel = useSelected()
  const pulse = usePulse()
  const col = (t: Parameters<typeof toneColour>[0]) => toneColour(t, P)
  const { hub, router } = m
  const up = col(m.uplinkTone)
  const pp = along(m.pulsePath, pulse)
  const ringFor = (d: NetDevice, r: number) => sel === d.id && <Ring at={d.pos} r={r} color={P.ink} />
  return (
    <group name="network-layer">
      {m.cams.map((c) => (
        <group key={c.dev.id}>
          <Wedge pts={c.wedge} color={col(c.dev.tone)} />
          <Camera d={c.dev} dirDeg={c.dir_deg} color={col(c.dev.tone)} />
          {ringFor(c.dev, 0.6)}
        </group>
      ))}

      {m.links.map((l, i) =>
        l.kind === 'eth' ? (
          <group key={i}>
            {(l.path ?? [l.a, l.b]).slice(1).map((q, j) => (
              <Line key={j} a={(l.path ?? [l.a, l.b])[j]} b={q} color={l.tone === 'ok' ? GREY : col(l.tone)} w={0.035} opacity={l.tone === 'ok' ? 0.5 : 0.85} />
            ))}
          </group>
        ) : (
          <Line key={i} a={l.a} b={l.b} color={l.kind === 'wifi' ? col(l.tone === 'ok' ? 'idle' : l.tone) : P.link} on={0.06} off={0.2} w={0.08} opacity={0.5} />
        ),
      )}

      {m.routes.map((r, i) => {
        const c = col(r.tone)
        const end = r.path[r.path.length - 1]
        const prev = r.path[r.path.length - 2]
        const ang = Math.atan2(end[1] - prev[1], end[0] - prev[0])
        return (
          <group key={i}>
            {r.path.slice(1).map((q, j) => (j >= 0 && r.style === 'dashed' ? <Line key={j} a={r.path[j]} b={q} color={c} on={0.3} off={0.2} opacity={r.backup ? 0.7 : 0.9} /> : <Line key={j} a={r.path[j]} b={q} color={c} w={0.08} />))}
            <mesh position={[end[0], 0.12, end[1]]} rotation={[-Math.PI / 2, 0, -ang - Math.PI / 2]}>
              <coneGeometry args={[0.2, 0.42, 14]} />
              <meshBasicMaterial color={c} />
            </mesh>
          </group>
        )
      })}
      <mesh position={[pp[0], 0.16, pp[1]]} renderOrder={8}>
        <sphereGeometry args={[0.14, 12, 10]} />
        <meshBasicMaterial color={up} />
      </mesh>

      {/* edge box: a small cabinet in the back office / store room */}
      <group position={[hub.pos[0], 0, hub.pos[1]]}>
        <mesh position={[0, 0.45, 0]}>
          <boxGeometry args={[0.8, 0.9, 0.45]} />
          <meshStandardMaterial color={DARK} roughness={0.6} />
        </mesh>
        <mesh position={[0, 0.74, 0.231]}>
          <boxGeometry args={[0.5, 0.05, 0.01]} />
          <meshBasicMaterial color={P.link} />
        </mesh>
      </group>
      {ringFor(hub, 0.8)}

      {router && (
        <>
          <Stand at={router.pos} h={0.95}>
            <mesh position={[0, 1.02, 0]}>
              <boxGeometry args={[0.6, 0.14, 0.34]} />
              <meshStandardMaterial color={DARK} roughness={0.6} />
            </mesh>
            {[-0.16, 0.16].map((x) => (
              <mesh key={x} position={[x, 1.2, 0]}>
                <cylinderGeometry args={[0.012, 0.012, 0.24, 6]} />
                <meshBasicMaterial color={col(router.tone)} />
              </mesh>
            ))}
          </Stand>
          {ringFor(router, 0.6)}
        </>
      )}

      {m.others.map((o) => (
        <group key={o.id}>
          <Stand at={o.pos} h={0.9}>
            <mesh position={[0, 0.98, 0]}>
              <boxGeometry args={[0.4, 0.2, 0.3]} />
              <meshStandardMaterial color={DARK} roughness={0.6} />
            </mesh>
            <mesh position={[0, 0.98, 0.151]}>
              <boxGeometry args={[0.28, 0.04, 0.01]} />
              <meshBasicMaterial color={col(o.tone)} />
            </mesh>
          </Stand>
          {ringFor(o, 0.55)}
        </group>
      ))}

      {m.phones.map((p) => (
        <group key={p.dev.id}>
          <Stand at={p.dev.pos} h={0.85}>
            <mesh position={[0, 0.98, 0]}>
              <boxGeometry args={[0.2, 0.34, 0.04]} />
              <meshStandardMaterial color={DARK} roughness={0.5} />
            </mesh>
            <mesh position={[0, 0.98, 0.022]}>
              <boxGeometry args={[0.15, 0.27, 0.005]} />
              <meshBasicMaterial color={col(p.dev.tone)} />
            </mesh>
          </Stand>
          {ringFor(p.dev, 0.55)}
        </group>
      ))}
      {m.counter && (
        <>
          <mesh position={[m.counter.pos[0], 1.02, m.counter.pos[1]]}>
            <cylinderGeometry args={[0.22, 0.22, 0.04, 20]} />
            <meshBasicMaterial color={col(m.counter.tone)} />
          </mesh>
          {ringFor(m.counter, 0.7)}
        </>
      )}
      <HitProjector rootRef={rootRef} />
    </group>
  )
}

/** Moves the DOM tap targets to where their devices are on screen, then places the tags so that none overlap
 * (router, then edge, then the rest) and keeps the uplink label inside the stage. */
function HitProjector({ rootRef }: { rootRef: MutableRefObject<HTMLElement | null> }) {
  const v = useMemo(() => new THREE.Vector3(), [])
  useFrame((s) => {
    const root = rootRef.current
    if (!root) return
    const w = s.size.width
    const h = s.size.height
    const pins: { id: string; x: number; y: number; el: HTMLElement; tag: HTMLElement | null; prio: number }[] = []
    let uplink: { x: number; y: number; el: HTMLElement } | null = null
    root.querySelectorAll<HTMLElement>('.net-pins [data-px]').forEach((el) => {
      v.set(Number(el.dataset.px), Number(el.dataset.ph), Number(el.dataset.py)).project(s.camera)
      const x = (v.x * 0.5 + 0.5) * w
      const y = (-v.y * 0.5 + 0.5) * h
      const on = v.z > -1 && v.z < 1 && x > -40 && x < w + 40 && y > -40 && y < h + 40
      el.style.transform = `translate(${x.toFixed(1)}px, ${y.toFixed(1)}px)`
      el.style.opacity = on ? '1' : '0'
      el.style.pointerEvents = on ? 'auto' : 'none'
      if (!on) return
      const up = el.querySelector<HTMLElement>('.net-uplink')
      if (up) uplink = { x, y, el: up }
      else pins.push({ id: el.dataset.id ?? '', x, y, el, tag: el.querySelector<HTMLElement>('.nt'), prio: Number(el.dataset.prio ?? 5) })
    })

    // everything that must stay free of tags: controls, the badge and the scene's own floor labels
    const base = root.getBoundingClientRect()
    const blocks: Rect[] = []
    const take = (el: Element | null) => {
      if (!el || (el as HTMLElement).style.opacity === '0') return
      const r = el.getBoundingClientRect()
      if (r.width > 0) blocks.push({ x: r.left - base.left, y: r.top - base.top, w: r.width, h: r.height })
    }
    take(root.querySelector('.net-badge'))
    take(root.querySelector('.f3d-ui'))
    // the notes the page lays over the stage ("Simulated camera feed", "Floor size assumed") sit outside this root
    root.closest('.stage-view')?.querySelectorAll('.feedlabel, .assumed').forEach(take)
    // the scene moves its own labels after this runs (and they can change width), so keep a margin around each one
    root.querySelectorAll('.f3d-labels .lbl').forEach((l) => {
      const n = blocks.length
      take(l.querySelector('.lbl-tag'))
      if (blocks.length > n) {
        const b = blocks[n]
        blocks[n] = { x: b.x - 8, y: b.y - 6, w: b.w + 16, h: b.h + 12 }
      }
    })
    const bounds: Rect = { x: 4, y: 4, w: w - 8, h: h - 8 }

    // the uplink label never leaves the stage
    const u = uplink as { x: number; y: number; el: HTMLElement } | null
    if (u) {
      u.el.style.maxWidth = `${Math.max(80, w - 16)}px`
      const uw = u.el.offsetWidth
      const uh = u.el.offsetHeight
      // beside its arrow if that is free of the controls and floor labels, otherwise the nearest free spot; always inside the stage
      // A phone-sized stage has no room for a sentence over the floor; the top bar already shows the link.
      const roomy = w >= 520
      const spot = roomy ? placeLabels([{ id: '__uplink', prio: 0, w: uw, h: uh, cx: u.x, cy: u.y, r: 4, scan: true }], [], blocks, bounds, 3).get('__uplink') : undefined
      // No free spot (a phone-sized stage): leave the label out rather than draw it over other text.
      // The same words are in the Network badge and on the router's card.
      u.el.style.visibility = spot ? 'visible' : 'hidden'
      if (spot) {
        u.el.style.transform = `translate(${(spot.x - u.x).toFixed(1)}px, ${(spot.y - u.y).toFixed(1)}px)`
        blocks.push(spot)
      }
    }

    const dots: Dot[] = pins.map((p) => ({ id: p.id, x: p.x, y: p.y, r: 9 }))
    const reqs: LabelReq[] = pins
      .filter((p) => p.tag)
      .map((p) => ({ id: p.id, prio: p.prio, w: (p.tag as HTMLElement).offsetWidth, h: (p.tag as HTMLElement).offsetHeight, cx: p.x, cy: p.y, r: 9 }))
    const placed = placeLabels(reqs, dots, blocks, bounds, 3)
    for (const p of pins) {
      if (!p.tag) continue
      const r = placed.get(p.id)
      if (!r) p.tag.style.visibility = 'hidden'
      else {
        p.tag.style.visibility = 'visible'
        p.tag.style.transform = `translate(${(r.x - p.x).toFixed(1)}px, ${(r.y - p.y).toFixed(1)}px)`
      }
    }
  })
  return null
}

/** DOM tap targets (one per device, icon only) with a short tag where it helps, plus the label at the end of the uplink arrow. */
export function NetworkHits3D({ m }: { m: NetModel }) {
  const sel = useSelected()
  const { palette: P } = useTheme()
  const pin = (d: NetDevice, extra?: string) => (
    <div key={d.id} className="net-pin-pos" data-id={d.id} data-prio={d.prio} data-px={d.pos[0]} data-py={d.pos[1]} data-ph={d.h} style={{ opacity: 0 }}>
      <button
        type="button"
        data-net-hit
        className={`net-pin ${d.tone} ${sel === d.id ? 'sel' : ''} ${extra ?? ''}`}
        style={{ ['--tone' as string]: toneColour(d.tone, P) }}
        aria-label={d.label}
        aria-pressed={sel === d.id}
        onClick={() => selectDevice(d.id)}
        onPointerEnter={(e) => e.pointerType === 'mouse' && selectDevice(d.id)}
      >
        <i />
        {d.tag && <span className="nt">{d.tag}</span>}
      </button>
    </div>
  )
  return (
    <div className="net-pins">
      {m.cams.map((c) => pin(c.dev))}
      {pin(m.hub)}
      {m.router && pin(m.router)}
      {m.others.map((o) => pin(o, o.sub === 'kiosk' ? 'kiosk' : undefined))}
      {m.phones.map((p) => pin(p.dev, 'phone'))}
      {m.counter && pin(m.counter)}
      <div className="net-pin-pos" data-id="__uplink" data-px={m.serverAt[0]} data-py={m.serverAt[1]} data-ph={0.3} style={{ opacity: 0 }}>
        <span className={`net-uplink ${m.uplinkTone}`} style={{ ['--tone' as string]: toneColour(m.uplinkTone, P) }}>
          {m.uplinkShort} · to Flowline (simulated)
        </span>
      </div>
    </div>
  )
}
