// What-if options, recommendation, history and evaluation.
import type { Los } from './floor'
import type { WhatIfId } from './scenario'

export interface WhatIfOption {
  id: WhatIfId
  label: string
  blocked_s: number // passage at LOS D or worse during the horizon
  avg_wait_s: number
  peak_queue: number
  passage_los: Los // worst
  entrance_los: Los // worst
  staff_delta: number
  note: string
  recommended: boolean
}

export interface WhatIf {
  horizon_s: number
  computed_ms: number
  options: WhatIfOption[]
}

export interface Recommendation {
  move: WhatIfId
  title: string
  reason: string
  evidence: string[]
  confidence: number
  caveats: string[]
  source: 'hy4' | 'codebuddy' | 'fallback'
  model?: string | null
  latency_ms: number
  error?: string | null
}

export interface HistoryEvent {
  clock: string
  t: number
  kind: 'alert' | 'review' | 'dispatch' | 'ack' | 'done' | 'check' | 'scenario' | 'link'
  text: string
  passage_los?: Los | null
  entrance_los?: Los | null
}

export interface EvalPolicy {
  policy: 'none' | 'rule' | 'flowline'
  label: string
  blocked_s: number
  obstruction_to_alert_s: number | null
  missed_alerts: number
  false_alerts: number
  avg_wait_s: number
  abandoned: number
  staff_min: number
}

export interface Evaluation {
  runs: number
  scenario: string
  policies: EvalPolicy[]
  operator_decision_s: number | null // measured from live use: alert shown → dispatch pressed
  notes: string[]
}
