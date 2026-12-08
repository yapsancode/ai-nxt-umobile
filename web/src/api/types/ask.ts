// Ask HY4 (spec w1 B3): a question in plain words -> grounded answer from seeded simulation runs.

export interface AskIntent {
  kind?: 'expected_crowd' | 'staffing' | 'closing' | 'kiosks' | 'layout' | 'other' | string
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
  source?: 'hy4' | 'codebuddy' | 'template' | string
}
