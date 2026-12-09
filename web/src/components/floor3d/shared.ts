import * as THREE from 'three'
import type { Level, Pt } from '../../api/types'
import type { Palette } from '../../theme'

/** Camera and mode state shared between the DOM shell (pointer input) and the scene (useFrame). Mutated, never React state. */
export interface Ctl {
  mode: '3d' | 'plan'
  /** transition progress 0 (3D) .. 1 (Plan), linear in time */
  p: number
  /** eased progress */
  e: number
  // targets (set by input) and current damped values (used by the rig)
  az: number
  el: number
  uz: number
  uzp: number
  panx: number
  panz: number
  caz: number
  cel: number
  cuz: number
  cuzp: number
  cpx: number
  cpz: number
  /** 3D view: how far the view has been dragged, in metres along screen right / up (target and damped) */
  sx: number
  sy: number
  csx: number
  csy: number
  /** pixels per metre the rig last drew with, so a drag moves the floor exactly under the finger */
  zoom: number
}

export const ISO_AZ = (45 * Math.PI) / 180
export const ISO_EL = (35 * Math.PI) / 180
export const PLAN_EL = (89.5 * Math.PI) / 180
export const WALL_H = 2.6
export const FLAT_WALL_H = 0.15
export const CUT_WALL_H = 0.4
export const TRANSITION_S = 0.7

export function newCtl(mode: 'plan' | '3d'): Ctl {
  return {
    mode,
    p: mode === 'plan' ? 1 : 0,
    e: mode === 'plan' ? 1 : 0,
    az: ISO_AZ,
    el: ISO_EL,
    uz: 1,
    uzp: 1,
    panx: 0,
    panz: 0,
    caz: ISO_AZ,
    cel: ISO_EL,
    cuz: 1,
    cuzp: 1,
    cpx: 0,
    cpz: 0,
    sx: 0,
    sy: 0,
    csx: 0,
    csy: 0,
    zoom: 20,
  }
}

export const ease = (p: number) => (p < 0.5 ? 4 * p * p * p : 1 - Math.pow(-2 * p + 2, 3) / 2)
export const lerp = (a: number, b: number, t: number) => a + (b - a) * t

export interface Rect {
  x0: number
  y0: number
  x1: number
  y1: number
}

export const bboxOf = (poly: Pt[]): Rect => {
  let x0 = Infinity
  let y0 = Infinity
  let x1 = -Infinity
  let y1 = -Infinity
  for (const [x, y] of poly) {
    x0 = Math.min(x0, x)
    y0 = Math.min(y0, y)
    x1 = Math.max(x1, x)
    y1 = Math.max(y1, y)
  }
  return { x0, y0, x1, y1 }
}

/** '#RRGGBB' -> 'r,g,b' for rgba() strings. */
export const rgbOf = (hex: string) => `${parseInt(hex.slice(1, 3), 16)},${parseInt(hex.slice(3, 5), 16)},${parseInt(hex.slice(5, 7), 16)}`

/** Zone tint colour + opacity per level, from the theme palette. */
export const levelTint = (p: Palette): Record<Level, { color: string; opacity: number }> => ({
  clear: { color: p.blue, opacity: 0.1 },
  busy: { color: p.amber, opacity: 0.26 },
  crowded: { color: p.red, opacity: 0.16 },
  blocked: { color: p.red, opacity: 0.22 },
})

export interface LabelDef {
  id: string
  text: string
  /** plan metres */
  x: number
  y: number
  tone: 'blue' | 'amber' | 'red'
  /** preferred direction of the tag relative to the anchor, e.g. [-1,-1] = up-left */
  pref: [number, number]
  prio: number
  visible: boolean
}

/** Soft, blurred rounded-rect texture used as a fake contact shadow. */
export function softShadowTexture(): THREE.CanvasTexture {
  const c = document.createElement('canvas')
  c.width = c.height = 128
  const g = c.getContext('2d')!
  g.filter = 'blur(10px)'
  g.fillStyle = '#000'
  g.fillRect(30, 30, 68, 68)
  const t = new THREE.CanvasTexture(c)
  t.colorSpace = THREE.SRGBColorSpace
  return t
}

export function discShadowTexture(): THREE.CanvasTexture {
  const c = document.createElement('canvas')
  c.width = c.height = 64
  const g = c.getContext('2d')!
  const gr = g.createRadialGradient(32, 32, 2, 32, 32, 31)
  gr.addColorStop(0, 'rgba(0,0,0,0.6)')
  gr.addColorStop(0.55, 'rgba(0,0,0,0.35)')
  gr.addColorStop(1, 'rgba(0,0,0,0)')
  g.fillStyle = gr
  g.fillRect(0, 0, 64, 64)
  const t = new THREE.CanvasTexture(c)
  t.colorSpace = THREE.SRGBColorSpace
  return t
}

export function gridTexture(): THREE.CanvasTexture {
  const c = document.createElement('canvas')
  c.width = c.height = 128
  const g = c.getContext('2d')!
  g.fillStyle = '#ffffff'
  g.fillRect(0, 0, 128, 128)
  g.strokeStyle = 'rgba(40,40,36,0.16)'
  g.lineWidth = 2
  g.strokeRect(0, 0, 128, 128)
  const t = new THREE.CanvasTexture(c)
  t.colorSpace = THREE.SRGBColorSpace
  t.wrapS = t.wrapT = THREE.RepeatWrapping
  t.anisotropy = 8
  return t
}

export function hatchTexture(red = '255,107,94'): THREE.CanvasTexture {
  const c = document.createElement('canvas')
  c.width = c.height = 64
  const g = c.getContext('2d')!
  g.fillStyle = `rgba(${red},0.22)`
  g.fillRect(0, 0, 64, 64)
  g.strokeStyle = `rgba(${red},1)`
  g.lineWidth = 8
  g.beginPath()
  for (const o of [-64, 0, 64]) {
    g.moveTo(o, 64 + 0)
    g.lineTo(o + 64, 0)
  }
  g.stroke()
  const t = new THREE.CanvasTexture(c)
  t.colorSpace = THREE.SRGBColorSpace
  t.wrapS = t.wrapT = THREE.RepeatWrapping
  return t
}
