/**
 * A requestAnimationFrame that works in embedded and headless panes.
 *
 * Some embedded webviews (and headless Chrome) report `document.hidden === true`
 * forever. Native rAF then never fires, so anything that captured it at module
 * load — React Three Fiber's render loop included — never draws a frame and the
 * 3D floor stays a blank black canvas.
 *
 * This wrapper is installed BEFORE the app's other modules are imported (see
 * main.tsx). It races the native callback against a timer: whichever fires
 * first wins, the other is cancelled. On a normal visible tab that's the native
 * rAF (full frame rate, no extra work). In a hidden pane it's the timer, so the
 * scene still renders.
 */
const nativeRaf = window.requestAnimationFrame?.bind(window)
const nativeCancel = window.cancelAnimationFrame?.bind(window)

if (nativeRaf) {
  let nextId = 0
  const pending = new Map<number, { timer: number; native: number }>()

  window.requestAnimationFrame = (cb: FrameRequestCallback): number => {
    const id = ++nextId
    const timer = window.setTimeout(() => {
      if (pending.delete(id)) cb(performance.now())
    }, 16)
    const native = nativeRaf(() => {
      if (pending.delete(id)) {
        window.clearTimeout(timer)
        cb(performance.now())
      }
    })
    pending.set(id, { timer, native })
    return id
  }

  window.cancelAnimationFrame = (id: number): void => {
    const p = pending.get(id)
    if (!p) return
    pending.delete(id)
    window.clearTimeout(p.timer)
    nativeCancel?.(p.native)
  }
}
