/** Flowline mark: a queue line stepping around a held point, kept clear of the passage. */
export function LogoMark({ size = 22 }: { size?: number }) {
  return (
    <svg className="logo-mark" width={size} height={size} viewBox="0 0 32 32" aria-hidden="true" focusable="false">
      <rect className="logo-tile" x="0.5" y="0.5" width="31" height="31" rx="7.5" />
      <path
        d="M7 22.5H11.2C13.6 22.5 14.4 21 15 18.6L16.3 13.6C16.9 11.2 17.9 9.5 20.6 9.5H25"
        fill="none"
        stroke="#0000F2"
        strokeWidth="3.4"
        strokeLinecap="round"
        strokeLinejoin="round"
      />
      <circle cx="20.6" cy="16.4" r="2.7" fill="#EDB045" />
    </svg>
  )
}

/** Mark + wordmark, used in every header. */
export function Logo() {
  return (
    <div className="wordmark">
      <LogoMark />
      <span>Flowline</span>
    </div>
  )
}
