// One small label for how honest a number is: real, simulated, estimated, assumed or measured.
export type DataTagKind = 'real' | 'simulated' | 'estimated' | 'assumed' | 'measured'

const CLASS: Record<DataTagKind, string> = { real: 'real', simulated: 'sim', estimated: 'est', assumed: 'est', measured: 'real' }

export function DataTag({ kind, title }: { kind: DataTagKind; title?: string }) {
  return (
    <span className={`src-tag ${CLASS[kind]}`} title={title}>
      {kind.toUpperCase()}
    </span>
  )
}
