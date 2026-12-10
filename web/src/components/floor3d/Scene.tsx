import { useEffect, useLayoutEffect, useMemo, useRef, type MutableRefObject } from 'react'
import { useFrame, useThree } from '@react-three/fiber/legacy'
import * as THREE from 'three'
import { RoundedBoxGeometry } from 'three/examples/jsm/geometries/RoundedBoxGeometry.js'
import type { Level, Pt, Space } from '../../api/types'
import { counterOpenFlags, laneOpenFlags, type Dot } from '../FloorPlan'
import { People } from './People'
import { NetworkLayer3D } from '../network/NetworkLayer3D'
import { BarrierGate3D } from '../BarrierGate'
import type { BarrierStatus } from '../../api/types'
import type { NetModel } from '../network/netModel'
import { useTheme } from '../../theme'
import {
  CUT_WALL_H,
  FLAT_WALL_H,
  ISO_AZ,
  ISO_EL,
  levelTint,
  rgbOf,
  PLAN_EL,
  TRANSITION_S,
  WALL_H,
  bboxOf,
  ease,
  gridTexture,
  hatchTexture,
  lerp,
  softShadowTexture,
  type Ctl,
  type LabelDef,
  type Rect,
} from './shared'

// ------------------------------------------------------------------ camera rig

function basis(az: number, el: number) {
  const ce = Math.cos(el)
  const dir = new THREE.Vector3(-Math.sin(az) * ce, Math.sin(el), Math.cos(az) * ce)
  const f = dir.clone().negate()
  const r = new THREE.Vector3(-f.z, 0, f.x).normalize()
  const u = new THREE.Vector3().crossVectors(r, f).normalize()
  return { dir, r, u }
}

function fit(az: number, el: number, W: number, D: number, H: number, vw: number, vh: number) {
  const { r, u } = basis(az, el)
  const c = new THREE.Vector3(W / 2, 0, D / 2)
  let x0 = Infinity
  let x1 = -Infinity
  let y0 = Infinity
  let y1 = -Infinity
  const p = new THREE.Vector3()
  for (const x of [0, W])
    for (const y of [0, H])
      for (const z of [0, D]) {
        p.set(x, y, z).sub(c)
        const sx = p.dot(r)
        const sy = p.dot(u)
        x0 = Math.min(x0, sx)
        x1 = Math.max(x1, sx)
        y0 = Math.min(y0, sy)
        y1 = Math.max(y1, sy)
      }
  const zoom = Math.min((vw * 0.9) / (x1 - x0), (vh * 0.9) / (y1 - y0))
  return { zoom, ox: (x0 + x1) / 2, oy: (y0 + y1) / 2 }
}

function Rig({ space, ctl }: { space: Space; ctl: Ctl }) {
  const W = space.width_m
  const D = space.depth_m
  useFrame((state, dt) => {
    const cam = state.camera as THREE.OrthographicCamera
    const { width, height } = state.size
    if (!width || !height) return
    dt = Math.min(dt, 0.1)
    // mode progress + easing
    const goal = ctl.mode === 'plan' ? 1 : 0
    const step = dt / TRANSITION_S
    ctl.p = ctl.p < goal ? Math.min(goal, ctl.p + step) : Math.max(goal, ctl.p - step)
    ctl.e = ease(ctl.p)
    const k = 1 - Math.exp(-dt * 12)
    ctl.caz += (ctl.az - ctl.caz) * k
    ctl.cel += (ctl.el - ctl.cel) * k
    ctl.cuz += (ctl.uz - ctl.cuz) * k
    ctl.cuzp += (ctl.uzp - ctl.cuzp) * k
    ctl.cpx += (ctl.panx - ctl.cpx) * k
    ctl.cpz += (ctl.panz - ctl.cpz) * k
    ctl.csx += (ctl.sx - ctl.csx) * k
    ctl.csy += (ctl.sy - ctl.csy) * k
    const e = ctl.e
    const az = lerp(ctl.caz, 0, e)
    const el = lerp(ctl.cel, PLAN_EL, e)
    const H = lerp(WALL_H, 0.2, e)
    const fIso = fit(ISO_AZ, ISO_EL, W, D, WALL_H, width, height)
    const fPlan = fit(0, PLAN_EL, W, D, 0.2, width, height)
    const cur = fit(az, el, W, D, H, width, height)
    const zoom = Math.min(lerp(fIso.zoom * ctl.cuz, fPlan.zoom * ctl.cuzp, e), cur.zoom * lerp(ctl.cuz, ctl.cuzp, e))
    const { dir, r, u } = basis(az, el)
    const t = new THREE.Vector3(W / 2, 0, D / 2)
    t.addScaledVector(r, cur.ox).addScaledVector(u, cur.oy)
    t.x += ctl.cpx * e
    t.z += ctl.cpz * e
    // 3D: the view angle is fixed (isometric); dragging slides the floor across the screen
    t.addScaledVector(r, ctl.csx * (1 - e)).addScaledVector(u, ctl.csy * (1 - e))
    cam.position.copy(t).addScaledVector(dir, 90)
    cam.up.set(0, 1, 0)
    cam.lookAt(t)
    if (cam.zoom !== zoom || cam.near !== 1) {
      cam.zoom = zoom
      cam.near = 1
      cam.far = 300
    }
    ctl.zoom = zoom
    cam.updateProjectionMatrix()
  })
  return null
}

// ------------------------------------------------------------------ floor

function Floor({ space }: { space: Space }) {
  const S = useTheme().palette.scene
  const W = space.width_m
  const D = space.depth_m
  const grid = useMemo(() => {
    const t = gridTexture()
    t.repeat.set(W / 0.5, D / 0.5)
    return t
  }, [W, D])
  useEffect(() => () => grid.dispose(), [grid])
  const rim = 0.45
  return (
    <group>
      <mesh position={[W / 2, -0.25, D / 2]}>
        <boxGeometry args={[W + rim * 2, 0.5, D + rim * 2]} />
        <meshStandardMaterial color={S.slabSide} roughness={0.95} />
      </mesh>
      <mesh rotation-x={-Math.PI / 2} position={[W / 2, 0.002, D / 2]}>
        <planeGeometry args={[W + rim * 2, D + rim * 2]} />
        <meshStandardMaterial color={S.rim} roughness={0.95} />
      </mesh>
      <mesh rotation-x={-Math.PI / 2} position={[W / 2, 0.008, D / 2]}>
        <planeGeometry args={[W, D]} />
        <meshStandardMaterial color={S.floor} map={grid} roughness={0.92} />
      </mesh>
    </group>
  )
}

// ------------------------------------------------------------------ walls

interface Piece {
  s0: number
  s1: number
  y0: number
  y1: number
  glass: boolean
}
interface WallGeo {
  mid: [number, number]
  len: number
  angle: number
  th: number
  pieces: Piece[]
  nx: number
  ny: number
}

function buildWalls(space: Space): WallGeo[] {
  const W = space.width_m
  const D = space.depth_m
  const cx = W / 2
  const cy = D / 2
  const corner = (p: Pt) => (p[0] === 0 || p[0] === W) && (p[1] === 0 || p[1] === D)
  return space.walls.map((w) => {
    const dx = w.b[0] - w.a[0]
    const dy = w.b[1] - w.a[1]
    const L = Math.hypot(dx, dy)
    const ux = dx / L
    const uy = dy / L
    const th = Math.max(w.thickness_m, 0.15)
    const ext0 = corner(w.a) ? th / 2 : 0
    const ext1 = corner(w.b) ? th / 2 : 0
    const len = L + ext0 + ext1
    // openings collinear with and inside this wall, in local coordinates along the wall (0 = start of extended wall)
    const gaps: { s0: number; s1: number; glass: boolean }[] = []
    for (const o of space.openings) {
      const cross = (p: Pt) => Math.abs((p[0] - w.a[0]) * uy - (p[1] - w.a[1]) * ux)
      if (cross(o.a) > 0.05 || cross(o.b) > 0.05) continue
      let s0 = (o.a[0] - w.a[0]) * ux + (o.a[1] - w.a[1]) * uy
      let s1 = (o.b[0] - w.a[0]) * ux + (o.b[1] - w.a[1]) * uy
      if (s0 > s1) [s0, s1] = [s1, s0]
      if (s1 <= 0.01 || s0 >= L - 0.01) continue
      gaps.push({ s0: Math.max(0, s0) + ext0, s1: Math.min(L, s1) + ext0, glass: o.kind === 'window' })
    }
    gaps.sort((a, b) => a.s0 - b.s0)
    const pieces: Piece[] = []
    let cur = 0
    for (const g of gaps) {
      if (g.s0 > cur + 0.01) pieces.push({ s0: cur, s1: g.s0, y0: 0, y1: WALL_H, glass: false })
      if (g.glass) {
        pieces.push({ s0: g.s0, s1: g.s1, y0: 0, y1: 0.9, glass: false })
        pieces.push({ s0: g.s0, s1: g.s1, y0: 0.9, y1: 2.1, glass: true })
        pieces.push({ s0: g.s0, s1: g.s1, y0: 2.1, y1: WALL_H, glass: false })
      }
      cur = Math.max(cur, g.s1)
    }
    if (len > cur + 0.01) pieces.push({ s0: cur, s1: len, y0: 0, y1: WALL_H, glass: false })
    const mx = (w.a[0] + w.b[0]) / 2 + ((ext1 - ext0) / 2) * ux
    const my = (w.a[1] + w.b[1]) / 2 + ((ext1 - ext0) / 2) * uy
    let nx = uy
    let ny = -ux
    if (nx * (mx - cx) + ny * (my - cy) < 0) {
      nx = -nx
      ny = -ny
    }
    return { mid: [mx, my], len, angle: -Math.atan2(dy, dx), th, pieces, nx, ny }
  })
}

const smooth01 = (x: number) => {
  const t = Math.min(1, Math.max(0, x))
  return t * t * (3 - 2 * t)
}

function Walls({ space, ctl }: { space: Space; ctl: Ctl }) {
  const S = useTheme().palette.scene
  const walls = useMemo(() => buildWalls(space), [space])
  const refs = useRef<(THREE.Group | null)[]>([])
  const hs = useRef<number[]>([])
  useFrame((_, dt) => {
    dt = Math.min(dt, 0.1)
    const ca = ctl.caz * (1 - ctl.e)
    // horizontal direction from the model toward the camera, in plan metres
    const hx = -Math.sin(ca)
    const hy = Math.cos(ca)
    const k = 1 - Math.exp(-dt * 14)
    walls.forEach((w, i) => {
      const g = refs.current[i]
      if (!g) return
      const facing = w.nx * hx + w.ny * hy
      const cut = smooth01((facing - 0.1) / 0.35)
      const hIso = lerp(WALL_H, CUT_WALL_H, cut)
      const target = lerp(hIso, FLAT_WALL_H, ctl.e)
      const cur = hs.current[i] ?? target
      const next = ctl.e === 0 || ctl.e === 1 ? cur + (target - cur) * k : target
      hs.current[i] = next
      g.scale.y = next / WALL_H
    })
  })
  return (
    <>
      {walls.map((w, i) => (
        <group key={i} position={[w.mid[0], 0, w.mid[1]]} rotation-y={w.angle}>
          <group ref={(g) => void (refs.current[i] = g)}>
            {w.pieces.map((p, j) => (
              <mesh key={j} position={[(p.s0 + p.s1) / 2 - w.len / 2, (p.y0 + p.y1) / 2, 0]}>
                <boxGeometry args={[p.s1 - p.s0, p.y1 - p.y0, p.glass ? w.th * 0.35 : w.th]} />
                {p.glass ? (
                  <meshStandardMaterial color="#27303F" roughness={0.15} metalness={0.5} transparent opacity={0.82} />
                ) : (
                  <meshStandardMaterial color={S.wall} roughness={0.9} />
                )}
              </mesh>
            ))}
          </group>
        </group>
      ))}
    </>
  )
}

// ------------------------------------------------------------------ fixtures

function useGeo<T extends THREE.BufferGeometry>(make: () => T, deps: unknown[]): T {
  // eslint-disable-next-line react-hooks/exhaustive-deps
  const g = useMemo(make, deps)
  useEffect(() => () => g.dispose(), [g])
  return g
}

function Bevel({ w, h, d, y, color, x = 0, z = 0, r = 0.035, rough = 0.85 }: { w: number; h: number; d: number; y: number; color: string; x?: number; z?: number; r?: number; rough?: number }) {
  const g = useGeo(() => new RoundedBoxGeometry(w, h, d, 2, Math.min(r, w / 2.2, h / 2.2, d / 2.2)), [w, h, d, r])
  return (
    <mesh geometry={g} position={[x, y + h / 2, z]}>
      <meshStandardMaterial color={color} roughness={rough} />
    </mesh>
  )
}

function Fixture({ f, r, ctl, open, shadowTex }: { f: Space['fixtures'][number]; r: Rect; ctl: Ctl; open: boolean; shadowTex: THREE.Texture }) {
  const shadowK = useTheme().palette.scene.shadowOpacity / 0.9
  const ref = useRef<THREE.Group>(null)
  useFrame(() => {
    if (ref.current) ref.current.scale.y = 1 - 0.94 * ctl.e
  })
  const w = r.x1 - r.x0
  const d = r.y1 - r.y0
  const cx = (r.x0 + r.x1) / 2
  const cz = (r.y0 + r.y1) / 2
  let body: React.ReactNode = null
  if (f.kind === 'shelf') {
    body = (
      <>
        <Bevel w={w} h={1.8} d={d} y={0} color="#74757C" />
        {[0.5, 0.95, 1.4].map((y) => (
          <Bevel key={y} w={w + 0.06} h={0.05} d={d + 0.06} y={y} color="#C4C4BE" r={0.015} />
        ))}
        <Bevel w={w + 0.08} h={0.06} d={d + 0.08} y={1.8} color="#D2D2CB" r={0.02} />
      </>
    )
  } else if (f.kind === 'table') {
    body = (
      <>
        <Bevel w={w - 0.1} h={0.8} d={d - 0.1} y={0} color="#8C8D94" />
        <Bevel w={w} h={0.09} d={d} y={0.8} color="#CFCFC8" r={0.025} />
        {[
          [-0.9, -0.25, 0.5, 0.28, 0.4, '#EFEFE9'],
          [-0.25, 0.2, 0.42, 0.3, 0.34, '#B8B8B2'],
          [0.35, -0.15, 0.55, 0.22, 0.36, '#E3E3DC'],
          [0.95, 0.2, 0.38, 0.34, 0.3, '#D0D0C9'],
        ].map(([ox, oz, bw, bh, bd, c], i) => (
          <Bevel key={i} w={bw as number} h={bh as number} d={bd as number} y={0.89} x={ox as number} z={oz as number} color={c as string} r={0.02} />
        ))}
      </>
    )
  } else if (f.kind === 'counter') {
    body = (
      <>
        <Bevel w={w} h={1.0} d={d} y={0} color="#A5A59F" />
        <Bevel w={w + 0.08} h={0.07} d={d + 0.08} y={1.0} color="#DCDCD5" r={0.02} />
        <Bevel w={0.5} h={0.14} d={0.38} y={1.07} x={-w / 2 + 0.6} color="#3A3A38" r={0.02} />
        <Bevel w={0.34} h={0.2} d={0.05} y={1.15} x={-w / 2 + 0.6} z={-0.12} color="#2A2A28" r={0.01} />
        {open && <Bevel w={w * 0.9} h={0.03} d={0.05} y={0.55} z={d / 2 + 0.01} color="#0000F2" r={0.01} rough={0.4} />}
      </>
    )
  } else {
    body = (
      <>
        <Bevel w={w} h={2.4} d={d} y={0} color="#B7B7B1" r={0.05} />
        <Bevel w={w + 0.06} h={0.06} d={d + 0.06} y={2.4} color="#D6D6CF" r={0.02} />
      </>
    )
  }
  return (
    <>
      <mesh rotation-x={-Math.PI / 2} position={[cx + 0.12, 0.014, cz - 0.1]} renderOrder={1}>
        <planeGeometry args={[w + 0.9, d + 0.9]} />
        <meshBasicMaterial map={shadowTex} transparent opacity={0.55 * shadowK} depthWrite={false} />
      </mesh>
      <group ref={ref} position={[cx, 0.01, cz]}>
        {body}
      </group>
    </>
  )
}

function Fixtures({ space, ctl, lanesOpen, openById }: { space: Space; ctl: Ctl; lanesOpen: number; openById?: Record<string, boolean> }) {
  const shadowTex = useMemo(() => softShadowTexture(), [])
  useEffect(() => () => shadowTex.dispose(), [shadowTex])
  const openKey = JSON.stringify(openById ?? {})
  // eslint-disable-next-line react-hooks/exhaustive-deps -- keyed by the open states' content
  const counterOn = useMemo(() => counterOpenFlags(space, laneOpenFlags(space, { lanesOpen, openById })), [space, lanesOpen, openKey])
  return (
    <>
      {space.fixtures
        .filter((f) => f.kind !== 'barrier')
        .map((f) => (
          <Fixture key={f.id} f={f} r={bboxOf(f.poly)} ctl={ctl} open={f.kind === 'counter' && counterOn(f.id)} shadowTex={shadowTex} />
        ))}
    </>
  )
}

// ------------------------------------------------------------------ stanchions and belts

function Barriers({ space, ctl }: { space: Space; ctl: Ctl }) {
  const posts = useMemo(() => {
    const out: { x: number; z: number }[] = []
    const belts: { x: number; z: number; len: number; ang: number }[] = []
    for (const f of space.fixtures) {
      if (f.kind !== 'barrier') continue
      for (let i = 0; i < f.poly.length; i++) {
        const [x, y] = f.poly[i]
        out.push({ x, z: y })
        if (i === f.poly.length - 1) continue
        const [x2, y2] = f.poly[i + 1]
        const L = Math.hypot(x2 - x, y2 - y)
        const n = Math.max(1, Math.ceil(L / 0.9))
        for (let j = 1; j < n; j++) out.push({ x: x + ((x2 - x) * j) / n, z: y + ((y2 - y) * j) / n })
        belts.push({ x: (x + x2) / 2, z: (y + y2) / 2, len: L, ang: -Math.atan2(y2 - y, x2 - x) })
      }
    }
    return { out, belts }
  }, [space])
  const ref = useRef<THREE.Group>(null)
  useFrame(() => {
    if (ref.current) ref.current.scale.y = 1 - 0.94 * ctl.e
  })
  const g = useMemo(() => {
    const post = new THREE.CylinderGeometry(0.028, 0.028, 0.95, 10)
    post.translate(0, 0.475, 0)
    const foot = new THREE.CylinderGeometry(0.13, 0.15, 0.035, 18)
    foot.translate(0, 0.018, 0)
    const cap = new THREE.SphereGeometry(0.055, 12, 8)
    cap.translate(0, 0.97, 0)
    return { post, foot, cap }
  }, [])
  useEffect(() => () => Object.values(g).forEach((x) => x.dispose()), [g])
  return (
    <group ref={ref} position={[0, 0.01, 0]}>
      {posts.out.map((p, i) => (
        <group key={i} position={[p.x, 0, p.z]}>
          <mesh geometry={g.post}>
            <meshStandardMaterial color="#44443F" roughness={0.5} metalness={0.4} />
          </mesh>
          <mesh geometry={g.foot}>
            <meshStandardMaterial color="#2F2F2C" roughness={0.5} metalness={0.4} />
          </mesh>
          <mesh geometry={g.cap}>
            <meshStandardMaterial color="#44443F" roughness={0.45} metalness={0.4} />
          </mesh>
        </group>
      ))}
      {posts.belts.map((b, i) => (
        <mesh key={i} position={[b.x, 0.84, b.z]} rotation-y={b.ang}>
          <boxGeometry args={[b.len, 0.06, 0.012]} />
          <meshStandardMaterial color="#2C2C2A" roughness={0.7} />
        </mesh>
      ))}
    </group>
  )
}

// ------------------------------------------------------------------ zones

function Dashed({ poly, color, opacity, y, closed = true }: { poly: Pt[]; color: string; opacity: number; y: number; closed?: boolean }) {
  const ref = useRef<THREE.InstancedMesh>(null)
  const items = useMemo(() => {
    const out: { x: number; z: number; len: number; ang: number }[] = []
    const n = poly.length
    for (let i = 0; i < (closed ? n : n - 1); i++) {
      const [x, yy] = poly[i]
      const [x2, y2] = poly[(i + 1) % n]
      const L = Math.hypot(x2 - x, y2 - yy)
      const ux = (x2 - x) / L
      const uy = (y2 - yy) / L
      const dash = 0.35
      const gap = 0.25
      for (let s = 0; s < L - 0.05; s += dash + gap) {
        const e = Math.min(L, s + dash)
        const m = (s + e) / 2
        out.push({ x: x + ux * m, z: yy + uy * m, len: e - s, ang: -Math.atan2(y2 - yy, x2 - x) })
      }
    }
    return out
  }, [poly, closed])
  useLayoutEffect(() => {
    const m = ref.current
    if (!m) return
    const o = new THREE.Object3D()
    items.forEach((it, i) => {
      o.position.set(it.x, y, it.z)
      o.rotation.set(0, it.ang, 0)
      o.scale.set(it.len, 1, 1)
      o.updateMatrix()
      m.setMatrixAt(i, o.matrix)
    })
    m.instanceMatrix.needsUpdate = true
  }, [items, y])
  const geo = useGeo(() => new THREE.BoxGeometry(1, 0.006, 0.07), [])
  return (
    <instancedMesh key={items.length} ref={ref} args={[geo, undefined, items.length]} frustumCulled={false} renderOrder={2}>
      <meshBasicMaterial color={color} transparent opacity={opacity} depthWrite={false} />
    </instancedMesh>
  )
}

function ZoneFill({ poly, color, opacity, y }: { poly: Pt[]; color: string; opacity: number; y: number }) {
  const geo = useGeo(() => {
    const s = new THREE.Shape(poly.map(([x, yy]) => new THREE.Vector2(x, -yy)))
    const g = new THREE.ShapeGeometry(s)
    g.rotateX(-Math.PI / 2)
    return g
  }, [poly])
  return (
    <mesh geometry={geo} position={[0, y, 0]} renderOrder={1}>
      <meshBasicMaterial color={color} transparent opacity={opacity} depthWrite={false} side={THREE.DoubleSide} />
    </mesh>
  )
}

function Hatch({ target }: { target: Rect | null }) {
  const ref = useRef<THREE.Mesh>(null)
  const redRgb = rgbOf(useTheme().palette.red)
  const tex = useMemo(() => hatchTexture(redRgb), [redRgb])
  const mat = useRef<THREE.MeshBasicMaterial>(null)
  const cur = useRef<Rect & { a: number }>({ x0: 0, y0: 0, x1: 1, y1: 1, a: 0 })
  useEffect(() => () => tex.dispose(), [tex])
  const geo = useGeo(() => {
    const g = new THREE.PlaneGeometry(1, 1)
    g.rotateX(-Math.PI / 2)
    return g
  }, [])
  useFrame((_, dt) => {
    const m = ref.current
    if (!m) return
    const c = cur.current
    const k = 1 - Math.exp(-Math.min(dt, 0.1) * 8)
    if (target) {
      if (c.a < 0.02) Object.assign(c, target)
      c.x0 += (target.x0 - c.x0) * k
      c.x1 += (target.x1 - c.x1) * k
      c.y0 += (target.y0 - c.y0) * k
      c.y1 += (target.y1 - c.y1) * k
      c.a += (1 - c.a) * k
    } else c.a += (0 - c.a) * k
    m.visible = c.a > 0.02
    const w = Math.max(0.1, c.x1 - c.x0)
    const h = Math.max(0.1, c.y1 - c.y0)
    m.position.set((c.x0 + c.x1) / 2, 0.03, (c.y0 + c.y1) / 2)
    m.scale.set(w, 1, h)
    tex.repeat.set(w / 0.45, h / 0.45)
    if (mat.current) mat.current.opacity = c.a
  })
  return (
    <mesh ref={ref} geometry={geo} renderOrder={3} visible={false}>
      <meshBasicMaterial ref={mat} map={tex} transparent depthWrite={false} />
    </mesh>
  )
}

function Zones({ space, walkway, entrance, lanesOpen, hatch }: { space: Space; walkway: Level; entrance: Level; lanesOpen: number; hatch: Rect | null }) {
  const passage = space.zones.find((z) => z.kind === 'passage')
  const entry = space.zones.find((z) => z.kind === 'entry')
  const queues = space.zones.filter((z) => z.kind === 'queue')
  const P = useTheme().palette
  const tint = levelTint(P)
  const wt = tint[walkway]
  const et = tint[entrance]
  const dashCol = (l: Level) => (l === 'clear' ? P.neutralDash : l === 'busy' ? P.amber : P.red)
  return (
    <>
      {passage && (
        <>
          <ZoneFill poly={passage.poly} color={wt.color} opacity={wt.opacity} y={0.02} />
          <Dashed poly={passage.poly} color={dashCol(walkway)} opacity={0.95} y={0.024} />
        </>
      )}
      {entry && (
        <>
          <ZoneFill poly={entry.poly} color={et.color} opacity={et.opacity} y={0.02} />
          <Dashed poly={entry.poly} color={dashCol(entrance)} opacity={0.95} y={0.024} />
        </>
      )}
      {queues.map((q, i) => {
        const on = i < Math.max(1, lanesOpen)
        return (
          <group key={q.id}>
            <ZoneFill poly={q.poly} color={P.amber} opacity={on ? 0.14 : 0.05} y={0.018} />
            <Dashed poly={q.poly} color={P.amber} opacity={on ? 0.8 : 0.35} y={0.022} />
          </group>
        )
      })}
      <Hatch target={hatch} />
    </>
  )
}

// ------------------------------------------------------------------ labels (DOM overlay, projected every frame)

interface Placed {
  x0: number
  y0: number
  x1: number
  y1: number
}
const DIRS: [number, number][] = [
  [-1, -1],
  [1, -1],
  [-1, 1],
  [1, 1],
  [0, -1],
  [0, 1],
  [-1, 0],
  [1, 0],
]
const overlap = (a: Placed, b: Placed, pad = 6) => a.x0 < b.x1 + pad && a.x1 > b.x0 - pad && a.y0 < b.y1 + pad && a.y1 > b.y0 - pad

function Projector({ defsRef, rootRef, ctl }: { defsRef: MutableRefObject<LabelDef[]>; rootRef: MutableRefObject<HTMLElement | null>; ctl: Ctl }) {
  const state = useRef(new Map<string, { x: number; y: number; choice: string; init: boolean }>())
  const els = useRef(new Map<string, { el: HTMLElement; tag: HTMLElement; line: HTMLElement; w: number; h: number; text: string }>())
  const v = useMemo(() => new THREE.Vector3(), [])
  useFrame((s, dt) => {
    const root = rootRef.current
    if (!root) return
    dt = Math.min(dt, 0.1)
    const W = s.size.width
    const H = s.size.height
    const placed: Placed[] = []
    const blockers = root.querySelectorAll<HTMLElement>('[data-block]')
    blockers.forEach((b) => {
      const r = b.getBoundingClientRect()
      const o = root.getBoundingClientRect()
      placed.push({ x0: r.left - o.left, y0: r.top - o.top, x1: r.right - o.left, y1: r.bottom - o.top })
    })
    const k = 1 - Math.exp(-dt * 9)
    const defs = [...defsRef.current].sort((a, b) => a.prio - b.prio)
    for (const d of defs) {
      let rec = els.current.get(d.id)
      if (!rec || !rec.el.isConnected) {
        const el = root.querySelector<HTMLElement>(`[data-lbl="${d.id}"]`)
        if (!el) continue
        rec = { el, tag: el.querySelector<HTMLElement>('.lbl-tag')!, line: el.querySelector<HTMLElement>('.lbl-line')!, w: 0, h: 0, text: '' }
        els.current.set(d.id, rec)
      }
      if (rec.text !== d.text || !rec.w) {
        rec.w = rec.tag.offsetWidth
        rec.h = rec.tag.offsetHeight
        rec.text = d.text
      }
      v.set(d.x, 0.02, d.y).project(s.camera)
      const px = (v.x * 0.5 + 0.5) * W
      const py = (-v.y * 0.5 + 0.5) * H
      let st = state.current.get(d.id)
      if (!st) {
        st = { x: px, y: py, choice: '', init: false }
        state.current.set(d.id, st)
      }
      const snap = !st.init || ctl.p > 0 && ctl.p < 1
      st.init = true
      if (snap) {
        st.x = px
        st.y = py
      } else {
        st.x += (px - st.x) * k
        st.y += (py - st.y) * k
      }
      const ax = st.x
      const ay = st.y
      let picked: { bx: number; by: number; key: string } | null = null
      if (d.visible && (W >= 640 || d.prio <= 1) && ax > 0 && ax < W && ay > 0 && ay < H) {
        const order: [number, number][] = [d.pref, ...DIRS.filter((q) => q[0] !== d.pref[0] || q[1] !== d.pref[1])]
        const tries: { dir: [number, number]; dist: number }[] = []
        if (st.choice) {
          const [a, b, c] = st.choice.split(',').map(Number)
          tries.push({ dir: [a, b], dist: c })
        }
        for (const dist of [54, 92, 130]) for (const dir of order) tries.push({ dir, dist })
        for (const t of tries) {
          const bx = t.dir[0] < 0 ? -t.dist - rec.w : t.dir[0] > 0 ? t.dist : -rec.w / 2
          const by = t.dir[1] < 0 ? -t.dist * 0.7 - rec.h : t.dir[1] > 0 ? t.dist * 0.7 : -rec.h / 2
          const r: Placed = { x0: ax + bx, y0: ay + by, x1: ax + bx + rec.w, y1: ay + by + rec.h }
          if (r.x0 < 4 || r.y0 < 4 || r.x1 > W - 4 || r.y1 > H - 4) continue
          if (placed.some((p) => overlap(p, r))) continue
          picked = { bx, by, key: `${t.dir[0]},${t.dir[1]},${t.dist}` }
          placed.push(r)
          break
        }
      }
      if (!picked) {
        rec.el.style.opacity = '0'
        continue
      }
      st.choice = picked.key
      rec.el.style.opacity = '1'
      rec.el.style.transform = `translate(${ax.toFixed(1)}px, ${ay.toFixed(1)}px)`
      rec.tag.style.transform = `translate(${picked.bx.toFixed(1)}px, ${picked.by.toFixed(1)}px)`
      const ex = Math.min(Math.max(0, picked.bx), picked.bx + rec.w)
      const ey = Math.min(Math.max(0, picked.by), picked.by + rec.h)
      const len = Math.hypot(ex, ey)
      rec.line.style.width = `${len.toFixed(1)}px`
      rec.line.style.transform = `rotate(${Math.atan2(ey, ex)}rad)`
    }
  })
  return null
}

// ------------------------------------------------------------------ scene

export interface SceneProps {
  space: Space
  ctl: Ctl
  dots: Dot[]
  smooth: boolean
  walkway: Level
  entrance: Level
  lanesOpen: number
  /** Open state per checkout id (live); replays leave it out. */
  openById?: Record<string, boolean>
  hatch: Rect | null
  defsRef: MutableRefObject<LabelDef[]>
  rootRef: MutableRefObject<HTMLElement | null>
  /** Where the line would stand under a line option the owner is looking at (metres, head first). */
  preview?: [number, number][] | null
  /** The Network layer (devices and links), or null when it is off. */
  network?: NetModel | null
  /** The line barrier (live floor), drawn when switched on and placed. */
  barrier?: (BarrierStatus & { pos: [number, number] }) | null
}

/** The previewed line path: a translucent green band on the floor, one flat strip per segment. */
function LinePreview({ path }: { path: [number, number][] }) {
  const segs = useMemo(() => {
    const out: { x: number; z: number; len: number; ang: number }[] = []
    for (let i = 1; i < path.length; i++) {
      const [ax, ay] = path[i - 1]
      const [bx, by] = path[i]
      const len = Math.hypot(bx - ax, by - ay)
      if (len < 0.05) continue
      out.push({ x: (ax + bx) / 2, z: (ay + by) / 2, len: len + 0.5, ang: Math.atan2(by - ay, bx - ax) })
    }
    return out
  }, [path])
  return (
    <group position={[0, 0.03, 0]}>
      {segs.map((s, i) => (
        <mesh key={i} position={[s.x, 0, s.z]} rotation={[-Math.PI / 2, 0, -s.ang]} renderOrder={5}>
          <planeGeometry args={[s.len, 0.55]} />
          <meshBasicMaterial color="#7ED79B" transparent opacity={0.45} depthWrite={false} />
        </mesh>
      ))}
    </group>
  )
}

export function Scene({ space, ctl, dots, smooth, walkway, entrance, lanesOpen, openById, hatch, defsRef, rootRef, preview, network, barrier }: SceneProps) {
  const passage = useMemo(() => space.zones.find((z) => z.kind === 'passage')?.poly ?? null, [space])
  const gl = useThree((s) => s.gl)
  const { theme, palette } = useTheme()
  const S = palette.scene
  useEffect(() => {
    gl.toneMapping = THREE.NoToneMapping
  }, [gl])
  return (
    <>
      <color key={theme} attach="background" args={[S.bg]} />
      <hemisphereLight args={[S.hemiSky, S.hemiGround, S.hemi]} />
      <directionalLight position={[-14, 24, 16]} intensity={S.sun} color="#fff8ee" />
      <directionalLight position={[16, 10, -8]} intensity={0.35} color="#dfe6ff" />
      <Rig space={space} ctl={ctl} />
      <Floor space={space} />
      <Zones space={space} walkway={walkway} entrance={entrance} lanesOpen={lanesOpen} hatch={hatch} />
      <Fixtures space={space} ctl={ctl} lanesOpen={lanesOpen} openById={openById} />
      <Barriers space={space} ctl={ctl} />
      <Walls space={space} ctl={ctl} />
      {preview && preview.length > 1 && <LinePreview path={preview} />}
      <People dots={dots} smooth={smooth} passage={passage} ctl={ctl} />
      {barrier && <BarrierGate3D b={barrier} rootRef={rootRef} />}
      {network && <NetworkLayer3D m={network} rootRef={rootRef} />}
      <Projector defsRef={defsRef} rootRef={rootRef} ctl={ctl} />
    </>
  )
}

