// Settings and the data-kept statement.

export interface Settings {
  provider: 'tokenhub' | 'gemini' | 'openrouter' | 'deepseek' | 'openai' | 'custom'
  base_url: string
  api_key_set: boolean
  api_key_hint: string // e.g. "sk-…a9F2", never the full key
  fast_model: string // hy4-flash
  deep_model: string // hy4-flash
  engine: 'api' | 'cli' | 'off' // 'api' = own key; 'cli' = WorkBuddy CLI on the server computer; 'off' = built-in text
  timeout_s: number
  cli_model: string // model the WorkBuddy CLI is asked for (hy4-flash)
  cli_key_set: boolean // a CodeBuddy API key is saved for the CLI
  cli_key_hint: string // masked, never the key
  // Telegram floor alerts (optional, off until both a bot token and a chat id exist)
  telegram_on: boolean
  telegram_token_set: boolean
  telegram_token_hint: string // masked, never the token
  telegram_chat_id: string
}

/** One entry of GET /api/ai/providers (the provider picker). */
export interface ProviderPreset {
  provider: Settings['provider']
  name: string // 'Tencent HY4 Flash'
  base_url: string
  model: string // the fast model the preset applies
  openrouter_model: string | null // the same model's id through OpenRouter
}

/** GET /api/ai/cli/status, POST /api/ai/cli/check. The sign-in probe only runs on check. */
export interface CliStatus {
  installed: boolean
  version?: string
  signed_in: 'yes' | 'no' | 'unknown'
  how?: 'login' | 'api_key'
  detail?: string
  checked_at: string | null // null until Check was pressed
}

export interface SettingsTest {
  ok: boolean
  latency_ms: number
  model: string
  message: string
}

export interface TelegramTest {
  ok: boolean
  message: string
}

/** GET /api/archive: the SQLite session archive on the server. */
export interface ArchiveStatus {
  enabled: boolean
  /** File name only. */
  path?: string
  events: number
  zone_counts: number
  grid_frames: number
  /** UTC timestamp of the oldest stored count or grid. */
  oldest?: string
  size_bytes?: number
}

export interface DataKept {
  stored: string[]
  never_stored: string[]
  retention: string[]
}
