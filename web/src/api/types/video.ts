// Upload a clip -> analysed on the Flowline server -> a draft floor plan (docs/specs/video-floorplan.md).
import type { Space } from './floor'
import type { SpaceCheck } from './sites'

export type VideoStage = 'queued' | 'detect' | 'layout' | 'hy4' | 'done' | 'error'

/** One thing the draft contains and where it came from: the tracker saw it, it is a default, or HY4 named it. */
export interface VideoFound {
  what: string
  source: 'seen' | 'assumed' | 'hy4'
  detail?: string
  model?: string // the AI model that named it, e.g. 'hy4-flash'
}

export interface VideoMeasured {
  duration_s: number
  processed_fps: number
  people_tracked: number
  detector?: string
  tracker?: string
  observed: { people_waiting_mean: number; people_waiting_max: number; checkout_busy_pct: number; cashiers_on_duty: number }
  service_time: { value_s: number | null; samples: number; status: string; why: string }
  arrivals: { value_per_min: number | null; samples: number; status: string; why: string }
  walk_speed: { value_m_s: number | null; status: string; why: string }
}

export interface VideoDraft {
  space: Space
  found: VideoFound[]
  measured: VideoMeasured
  assumptions: string[]
  privacy: string
  /** The server's floor-plan check of the draft (errors are fixed in the editor). */
  check?: SpaceCheck
}

export interface VideoJob {
  job: string
  stage: VideoStage
  pct: number
  message: string
  elapsed_s: number
  file_name: string | null
  draft: VideoDraft | null
  error: string | null
}

/** The clip a saved floor plan was drafted from (kept: numbers only). */
export interface VideoSite {
  site_id: string
  clip: string
  measured: VideoMeasured
  found: VideoFound[]
}
