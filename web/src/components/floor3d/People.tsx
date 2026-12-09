import { useEffect, useMemo, useRef } from 'react'
import { useFrame } from '@react-three/fiber/legacy'
import * as THREE from 'three'
import type { Pt } from '../../api/types'
import { pointInPoly } from '../../geometry'
import type { Dot, DotKind } from '../FloorPlan'
import { dotColors } from '../FloorPlan'
import { useTheme, type Palette } from '../../theme'
import { discShadowTexture, type Ctl } from './shared'

const MAX = 400
const FADE_S = 0.3

// dotColors() semantics; staff is darkened (dark theme) because a light grey figure disappears on the grey model floor.
const colorsFor = (p: Palette): Record<DotKind, THREE.Color> => {
  const d = dotColors(p)
  return {
    shopper: new THREE.Color(d.shopper),
    passer: new THREE.Color(d.passer),
    staff: new THREE.Color(p.staff3d),
    group: new THREE.Color(d.group),
    waiting: new THREE.Color(d.waiting),
  }
}

interface P {
  x: number
  y: number
  fx: number
  fy: number
  tx: number
  ty: number
  t0: number
  dur: number
  k: DotKind
  ring: boolean
  a: number
  gone: boolean
  goneAt: number
  h: number
}

const newP = (d: Dot, ring: boolean, a: number): P => ({
  x: d.x,
  y: d.y,
  fx: d.x,
  fy: d.y,
  tx: d.x,
  ty: d.y,
  t0: 0,
  dur: 250,
  k: d.k,
  ring,
  a,
  gone: false,
  goneAt: 0,
  h: Math.PI / 2,
})

export function People({ dots, smooth, passage, ctl }: { dots: Dot[]; smooth: boolean; passage: Pt[] | null; ctl: Ctl }) {
  const body = useRef<THREE.InstancedMesh>(null)
  const head = useRef<THREE.InstancedMesh>(null)
  const shadow = useRef<THREE.InstancedMesh>(null)
  const ring = useRef<THREE.InstancedMesh>(null)
  const { palette } = useTheme()
  const colorsRef = useRef<Record<DotKind, THREE.Color>>(null as unknown as Record<DotKind, THREE.Color>)
  colorsRef.current = useMemo(() => colorsFor(palette), [palette])
  const store = useRef(new Map<number | string, P>())
  const lastUpdate = useRef(0)
  const est = useRef(250)
  const shadowTex = useMemo(() => discShadowTexture(), [])
  const dummy = useMemo(() => new THREE.Object3D(), [])

  const geos = useMemo(() => {
    const bodyG = new THREE.CapsuleGeometry(0.5, 0.6, 4, 10)
    const headG = new THREE.SphereGeometry(1, 14, 10)
    const shadowG = new THREE.PlaneGeometry(1, 1)
    shadowG.rotateX(-Math.PI / 2)
    const ringG = new THREE.RingGeometry(0.4, 0.52, 28)
    ringG.rotateX(-Math.PI / 2)
    return { bodyG, headG, shadowG, ringG }
  }, [])
  useEffect(
    () => () => {
      Object.values(geos).forEach((g) => g.dispose())
      shadowTex.dispose()
    },
    [geos, shadowTex],
  )

  // instance colour buffers must exist before the first render (shader variant is chosen then)
  useEffect(() => {
    for (const m of [body.current, head.current]) {
      if (!m) continue
      const c = new THREE.Color('#ffffff')
      for (let i = 0; i < MAX; i++) m.setColorAt(i, c)
      if (m.instanceColor) m.instanceColor.needsUpdate = true
      m.count = 0
    }
    if (shadow.current) shadow.current.count = 0
    if (ring.current) ring.current.count = 0
  }, [])

  // ingest a new frame of people (no React state: just mutate the store)
  useEffect(() => {
    const now = performance.now()
    const s = store.current
    const inPassage = (d: Dot) => d.k === 'waiting' && !!passage && pointInPoly([d.x, d.y], passage)
    const list = dots.length > MAX ? dots.slice(0, MAX) : dots
    if (!smooth) {
      list.forEach((d, i) => {
        const key = `i${i}`
        let p = s.get(key)
        if (!p) {
          p = newP(d, false, 1)
          s.set(key, p)
        }
        p.fx = p.tx = d.x
        p.fy = p.ty = d.y
        p.t0 = now
        p.dur = 1
        p.k = d.k
        p.ring = inPassage(d)
        p.a = 1
        p.gone = false
      })
      for (const key of [...s.keys()]) if (typeof key === 'string' && key.startsWith('i') && Number(key.slice(1)) >= list.length) s.delete(key)
      return
    }
    if (lastUpdate.current) est.current = est.current * 0.7 + Math.min(700, Math.max(120, now - lastUpdate.current)) * 0.3
    lastUpdate.current = now
    const seen = new Set<number | string>()
    list.forEach((d, i) => {
      const key = d.id ?? `i${i}`
      seen.add(key)
      let p = s.get(key)
      if (!p) {
        s.set(key, newP(d, inPassage(d), 0))
        return
      }
      if (p.gone) {
        p.gone = false
      }
      if (Math.hypot(d.x - p.tx, d.y - p.ty) > 4) {
        // teleport (scenario reset, seek): snap instead of sliding across the shop
        p.x = p.fx = p.tx = d.x
        p.y = p.fy = p.ty = d.y
      } else {
        p.fx = p.x
        p.fy = p.y
        p.tx = d.x
        p.ty = d.y
      }
      p.t0 = now
      p.dur = est.current
      p.k = d.k
      p.ring = inPassage(d)
    })
    for (const [key, p] of s) {
      if (!seen.has(key) && !p.gone) {
        p.gone = true
        p.goneAt = now
      }
    }
  }, [dots, smooth, passage])

  useFrame((_, dt) => {
    const b = body.current
    const h = head.current
    const sh = shadow.current
    const rg = ring.current
    if (!b || !h || !sh || !rg) return
    const now = performance.now()
    let n = 0
    let nr = 0
    const s = store.current
    for (const [key, p] of s) {
      if (p.gone && now - p.goneAt > FADE_S * 1000) {
        s.delete(key)
        continue
      }
      if (n >= MAX) break
      const f = p.dur <= 1 ? 1 : Math.min(1, (now - p.t0) / p.dur)
      const nx = p.fx + (p.tx - p.fx) * f
      const ny = p.fy + (p.ty - p.fy) * f
      const mx = nx - p.x
      const my = ny - p.y
      p.x = nx
      p.y = ny
      if (Math.abs(mx) + Math.abs(my) > 0.0015 && Math.abs(mx) + Math.abs(my) < 1) {
        const target = Math.atan2(mx, my)
        let d = target - p.h
        d = Math.atan2(Math.sin(d), Math.cos(d))
        p.h += d * Math.min(1, dt * 12)
      }
      let sc = 1
      if (p.gone) sc = Math.max(0, 1 - (now - p.goneAt) / (FADE_S * 1000))
      else if (p.a < 1) {
        p.a = Math.min(1, p.a + dt / FADE_S)
        sc = p.a
      }
      const e = sc * sc * (3 - 2 * sc)
      const fl = 1 - 0.72 * ctl.e // figures squash toward discs in Plan
      dummy.rotation.set(0, p.h, 0)
      dummy.position.set(p.x, 0.8 * e * fl + 0.01, p.y)
      dummy.scale.set(0.46 * e, 0.9 * e * fl, 0.3 * e)
      dummy.updateMatrix()
      b.setMatrixAt(n, dummy.matrix)
      dummy.rotation.set(0, 0, 0)
      dummy.position.set(p.x, 1.62 * e * fl + 0.01, p.y)
      dummy.scale.setScalar(0.135 * e)
      dummy.updateMatrix()
      h.setMatrixAt(n, dummy.matrix)
      dummy.position.set(p.x + 0.06, 0.012, p.y - 0.05)
      dummy.scale.set(0.95 * e, 1, 0.95 * e)
      dummy.updateMatrix()
      sh.setMatrixAt(n, dummy.matrix)
      b.setColorAt(n, colorsRef.current[p.k])
      h.setColorAt(n, colorsRef.current[p.k])
      if (p.ring && !p.gone) {
        dummy.position.set(p.x, 0.035, p.y)
        dummy.scale.setScalar(1)
        dummy.updateMatrix()
        rg.setMatrixAt(nr++, dummy.matrix)
      }
      n++
    }
    b.count = h.count = sh.count = n
    rg.count = nr
    b.instanceMatrix.needsUpdate = h.instanceMatrix.needsUpdate = sh.instanceMatrix.needsUpdate = rg.instanceMatrix.needsUpdate = true
    if (b.instanceColor) b.instanceColor.needsUpdate = true
    if (h.instanceColor) h.instanceColor.needsUpdate = true
  })

  return (
    <>
      <instancedMesh ref={shadow} args={[geos.shadowG, undefined, MAX]} frustumCulled={false} renderOrder={2}>
        <meshBasicMaterial map={shadowTex} transparent depthWrite={false} opacity={palette.scene.shadowOpacity} />
      </instancedMesh>
      <instancedMesh ref={ring} args={[geos.ringG, undefined, MAX]} frustumCulled={false} renderOrder={3}>
        <meshBasicMaterial color={palette.red} transparent opacity={0.95} depthWrite={false} side={THREE.DoubleSide} />
      </instancedMesh>
      <instancedMesh ref={body} args={[geos.bodyG, undefined, MAX]} frustumCulled={false}>
        <meshStandardMaterial roughness={0.85} metalness={0} />
      </instancedMesh>
      <instancedMesh ref={head} args={[geos.headG, undefined, MAX]} frustumCulled={false}>
        <meshStandardMaterial roughness={0.8} metalness={0} />
      </instancedMesh>
    </>
  )
}
