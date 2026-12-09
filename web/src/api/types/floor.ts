// Floor plan, people, and the per-zone record.
import type { CheckoutKind } from './scenario'

export type Los = 'A' | 'B' | 'C' | 'D' | 'E' | 'F'
export type Pt = [number, number]

export type NetUplink = 'wired' | '5g' | 'wired+5g_backup'
export type NetDeviceKind = 'camera' | 'edge' | 'router_5g' | 'switch_poe' | 'ap_wifi' | 'kiosk' | 'phone_dock'
export type NetLink = 'ethernet' | '5g' | 'wifi'

/** One sensor or network box on the plan (metres, same frame as the plan). */
export interface NetDevice {
  id: string
  kind: NetDeviceKind
  pos: Pt
  link: NetLink
  label: string
  note?: string
  /** Zone ids this device watches or serves. */
  covers?: string[]
}

/** How the space is connected: sensors, edge box and the link to the cloud. */
export interface Network {
  uplink: NetUplink
  /** One plain line for the owner. */
  summary: string
  /** Longer explanation shown when the owner taps the summary. */
  detail?: string
  devices: NetDevice[]
}

export interface Space {
  id: string
  name: string
  width_m: number
  depth_m: number
  assumed_dimensions: boolean
  /** Posts/barriers for guiding lines. Missing on an older server (see barriers.ts). */
  has_barriers?: boolean
  walls: { a: Pt; b: Pt; thickness_m: number }[]
  openings: { kind: 'door' | 'window'; a: Pt; b: Pt; label?: string }[]
  fixtures: { id: string; kind: 'shelf' | 'table' | 'counter' | 'store' | 'barrier'; label: string; poly: Pt[] }[]
  zones: { id: string; kind: 'entry' | 'queue' | 'passage' | 'service' | 'open'; label: string; poly: Pt[] }[]
  /** Checkouts: each lane is one checkout ("Checkout 1"); pos = where the customer stands to pay. */
  service_points: { id: string; label: string; lanes: { id: string; pos: Pt; kind?: CheckoutKind; label?: string }[] }[]
  cameras: { id: string; pos: Pt; dir_deg: number; fov_deg: number; range_m: number }[]
  /** Sensors, edge box and uplink. Missing on plans made before this existed. */
  network?: Network
}

export interface Person {
  id: number
  x: number
  y: number
  kind: 'shopper' | 'passer' | 'staff' | 'group'
  state: 'walking' | 'queuing' | 'serving' | 'standing'
}

/** The brief's sample record, one per zone. */
export interface ZoneRecord {
  window: string // "12:05-12:06"
  zone: string
  waiting_est: number | null // null = unknown
  arrivals_per_min: number | null
  passing_per_min: number | null
  passage_overlap_s: number
  frame_ts: string // "12:05:58.6"
  confidence: number // 0..1
  status: 'ok' | 'uncertain' | 'unknown'
  last_obs_age_s: number
}

export interface Grade {
  density: number // people per m², smoothed over a 2 × 2 m window and ~20 s
  los: Los
  worst_x?: number // where along the passage it is worst
}
