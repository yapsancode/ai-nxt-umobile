// Settings and the data-kept statement.

export interface Settings {
  provider: 'tokenhub' | 'workbuddy' | 'custom'
  base_url: string
  api_key_set: boolean
  api_key_hint: string // e.g. "sk-…a9F2", never the full key
  fast_model: string // hy4-flash
  deep_model: string // hy4
  engine: 'api' | 'codebuddy' | 'off'
  codebuddy_cmd: string
  timeout_s: number
  // Telegram floor alerts (optional, off until both a bot token and a chat id exist)
  telegram_on: boolean
  telegram_token_set: boolean
  telegram_token_hint: string // masked, never the token
  telegram_chat_id: string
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

export interface DataKept {
  stored: string[]
  never_stored: string[]
  retention: string[]
}
