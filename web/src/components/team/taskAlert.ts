import { useEffect, useRef, useState } from 'react'
import type { Task } from '../../api/types'

// Sound can only start after the user has touched the page once (browser rule), so remember that.
let interacted = false
let audio: AudioContext | null = null
if (typeof window !== 'undefined') {
  const unlock = () => {
    interacted = true
    try {
      audio ??= new AudioContext()
      void audio.resume()
    } catch {
      /* no WebAudio */
    }
  }
  window.addEventListener('pointerdown', unlock, { once: true })
  window.addEventListener('keydown', unlock, { once: true })
}

function beep() {
  if (!interacted || !audio) return
  try {
    const osc = audio.createOscillator()
    const gain = audio.createGain()
    osc.type = 'sine'
    osc.frequency.value = 880
    gain.gain.setValueAtTime(0.0001, audio.currentTime)
    gain.gain.exponentialRampToValueAtTime(0.25, audio.currentTime + 0.02)
    gain.gain.exponentialRampToValueAtTime(0.0001, audio.currentTime + 0.35)
    osc.connect(gain).connect(audio.destination)
    osc.start()
    osc.stop(audio.currentTime + 0.4)
  } catch {
    /* ignore */
  }
}

/** Vibrate, beep and flash when a task we have not seen before arrives (not for the ones already there on load). */
export function useNewTaskAlert(tasks: Task[] | undefined): boolean {
  const seen = useRef<Set<number> | null>(null)
  const [flash, setFlash] = useState(false)
  const timer = useRef<number | undefined>(undefined)
  useEffect(() => {
    if (!tasks) return
    if (seen.current === null) {
      seen.current = new Set(tasks.map((t) => t.id))
      return
    }
    const fresh = tasks.filter((t) => !seen.current!.has(t.id))
    fresh.forEach((t) => seen.current!.add(t.id))
    if (fresh.some((t) => t.status === 'sent')) {
      navigator.vibrate?.(200)
      beep()
      setFlash(true)
      window.clearTimeout(timer.current)
      timer.current = window.setTimeout(() => setFlash(false), 1800)
    }
  }, [tasks])
  useEffect(() => () => window.clearTimeout(timer.current), [])
  return flash
}
