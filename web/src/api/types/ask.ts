// Ask AI (spec w1 B3): a question in plain words -> grounded answer from seeded simulation runs.

export interface AskIntent {
  kind?: 'expected_crowd' | 'staffing' | 'closing' | 'kiosks' | 'layout' | 'advise' | 'capacity' | 'other' | string
  expected_people?: number | null
  date?: string | null
  weekday?: string | null
  open?: string | null
  close?: string | null
  target_wait_min?: number | null
}

export interface AskInputs {
  /** How many past days the profile was built from (a number, or the list of dates). */
  days_used?: number | string[] | null
  synthetic?: boolean
  /** Mean arrivals per 15 min over those days (or scaled to the expected total). */
  profile?: number[] | { t?: string; arrivals?: number }[] | null
}

export interface AskAnswer {
  intent?: AskIntent
  inputs_used?: AskInputs
  /** The numbers the answer is built from; shape depends on the intent. */
  result?: Record<string, unknown>
  answer: string
  source?: 'hy4' | 'template' | string
  /** A control plan for the live floor (advise questions), when the simulator found a better way than doing nothing. */
  proposal?: AskProposal | null
  /** The numbers of a `capacity` answer ("how many customers can we handle?"), all from the simulator. */
  capacity?: AskCapacity | null
}

/** What the floor can take before the line reaches the walkway, tested on an empty floor with today's set-up. */
export interface AskCapacity {
  /** People one line holds before it reaches the walkway */
  people_in_line: number
  /** What the open lanes can serve a minute */
  service_per_min: number
  /** The highest steady customers a minute at which the walkway stays clear (0 = even a few is too many) */
  safe_per_min: number
  /** The same with one more lane open, when the site has one left to open */
  safe_per_min_one_more?: number
  one_more_label?: string
  /** Arrivals a minute on the live floor now */
  now_per_min: number
  /** safe_per_min minus now_per_min; negative = already over */
  headroom_per_min: number
  minutes: number
  lanes_open: number
  seed: number
}

/** One setting of a control plan, as `from` -> `to`. */
export interface AskChange {
  control: 'lanes' | 'line' | 'line_limit' | 'line_hold' | 'cutoff'
  label: string
  from: string
  to: string
  /** lanes: the lane id to open or close */
  lane?: string
  /** lanes: 'open' / 'closed'; line: 'normal' / 'folded' / 'into_aisle' / 'shared'; line_limit and line_hold: people; cutoff: the line size it reopens at */
  value: 'open' | 'closed' | 'normal' | 'folded' | 'into_aisle' | 'shared' | number
}

export interface AskMetrics {
  blocked_s: number
  avg_wait_s: number
  peak_queue: number
  /** staffed lanes open */
  staff: number
  /** People asked to come back later (a line hold or cut-off), counted by the run */
  asked_back?: number
  /** Clock (HH:MM) when the walkway is clear and stays clear; null when it does not clear */
  clears_at?: string | null
}

/** What to do once the line has cleared (read off the same After run). */
export interface AskNext {
  /** HH:MM, or null when it does not happen inside the window */
  when: string | null
  trigger: string
  action: string
}

/** What the Ask box offers on an `advise` question: nothing is applied by asking. All numbers come from the simulator. */
export interface AskProposal {
  changes: AskChange[]
  before: AskMetrics
  after: AskMetrics
  minutes: number
  seed: number
  /** 1 lanes and layout, 2 every lane, 3 hold the line, 4 cut the line off: the lightest that clears the walkway */
  tier?: number
  /** How many plans the simulator tried */
  tried?: number
  /** The walkway clears and stays clear inside the window (false: the closest plan found) */
  clears?: boolean
  /** At most two things to do after it clears */
  next?: AskNext[]
}
