// Team roster, locations, task cards, join link (spec w1 B1). All optional: an older server has none of this.

export type MemberStatus = 'free' | 'on_task' | 'offline'

/** A named place on the floor (or a tapped point): metres. */
export interface Place {
  label: string
  x: number
  y: number
}

export interface TeamMember {
  /** Member id (number or string; used only to send a task to this person). */
  id: number | string
  name: string
  role?: string
  status: MemberStatus
  location?: Place | null
  task_id?: number | null
  /** When the current task started (ISO or clock text). */
  task_since?: string | null
  /** Seconds since we last heard from them, or a timestamp. */
  last_seen?: string | number | null
}

/** GET /api/team/suggest?x=&y= : the nearest free member. */
export interface TeamSuggest {
  id: number | string
  name: string
  distance_m?: number | null
  location?: Place | null
}

/** GET /api/join-qr */
export interface JoinQr {
  url: string
  code?: string
}

/** Task card state (spec): sent -> accepted -> on_way -> done, or cant. */
export type TaskState = 'sent' | 'accepted' | 'on_way' | 'done' | 'cant'
