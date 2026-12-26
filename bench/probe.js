// Bench probe (Electron). It posts the time to the first screen and the error count. With a drive
// spec (firstScreenOnly false) it then waits, scrolls the game grid and types into the game search
// box the same way KarUI's `--bench-drive` does, on the same `data-bench` nodes, and posts a second
// report (phase "interactive") with the frame intervals and keystroke latencies.
// Config: window.__KARUI_PROBE = { t0, report, firstScreenOnly, drive, engine } (written into this
// file by the bench, because HML's main uses loadFile and so has no query string), else the query
// string.
(() => {
  const q = new URLSearchParams(location.search)
  const cfg = window.__KARUI_PROBE || {}
  const t0 = +(cfg.t0 ?? q.get('t0')), report = cfg.report ?? q.get('report')
  const firstScreenOnly = cfg.firstScreenOnly !== false || !cfg.drive
  const drive = cfg.drive || {}
  const engine = cfg.engine || q.get('engine') || 'unknown'
  const R = { engine }
  // Counted from the first script on: this classic script runs before the module bundle does.
  let errorCount = 0
  window.addEventListener('error', () => { errorCount++ })
  window.addEventListener('unhandledrejection', () => { errorCount++ })
  const errors = () => errorCount + (window.__ERR || []).length
  const raf = () => new Promise(r => requestAnimationFrame(r)), sleep = ms => new Promise(r => setTimeout(r, ms))
  const send = body => fetch(report, { method: 'POST', mode: 'no-cors', headers: { 'content-type': 'text/plain' }, body: JSON.stringify(body) })
  const bench = name => document.querySelector(`[data-bench="${name}"]`)
  const round = x => +x.toFixed(2)

  // One step per frame, turning back at either end; each sample is that step's frame interval.
  async function scroll(I) {
    const sc = bench(drive.scrollTarget)
    if (!sc) throw new Error(`no [data-bench=${drive.scrollTarget}]`)
    if (sc.scrollHeight - sc.clientHeight <= 0) throw new Error(`[data-bench=${drive.scrollTarget}] does not scroll`)
    let down = true, last = await raf()
    for (let i = 0; i < drive.scrollSteps; i++) {
      const top = sc.scrollTop, max = sc.scrollHeight - sc.clientHeight
      if (down && top >= max - 0.5) down = false
      else if (!down && top <= 0.5) down = true
      sc.scrollTop = top + (down ? drive.scrollPx : -drive.scrollPx)
      const t = await raf()
      I.frameMs.push(round(t - last))
      last = t
    }
  }

  // Requests every frame until the returned stop() is called. An idle Chromium answers input with
  // an immediate catch-up frame stamped with the vsync before the key, whose drawing is presented a
  // vsync or two later; the next frame then starts at the next vsync, often well under a frame
  // after the key, so "the drawing frame and the next" would not span two frames. With frames
  // running, the frame drawing the value is a frame of the running loop. KarUI's drive keeps
  // GPUI's frames running the same way (an idle GPUI window has its own immediate frame).
  function keepFrames() {
    let on = true
    const tick = () => { if (on) requestAnimationFrame(tick) }
    requestAnimationFrame(tick)
    return () => { on = false }
  }

  // One key every keyIntervalMs: a real keystroke (the main process presses it, over CDP) -> the
  // frame after the first frame drawing the new value, as KarUI's drive samples it.
  async function type(I) {
    const inp = bench(drive.typeTarget)
    if (!inp) throw new Error(`no [data-bench=${drive.typeTarget}]`)
    inp.focus()
    const stop = keepFrames()
    // The first key also lands on running frames, not on the loop's first (catch-up) frame.
    try { await raf(); await raf(); await typeKeys(I, inp) } finally { stop() }
  }

  async function typeKeys(I, inp) {
    const start = performance.now()
    let v = inp.value
    for (let k = 0; k < drive.typeText.length; k++) {
      const wait = start + k * drive.keyIntervalMs - performance.now()
      if (wait > 0) await sleep(wait)
      const ch = drive.typeText[k]
      v += ch
      const pressed = new Promise(r => inp.addEventListener('keydown', e => r(e.timeStamp), { capture: true, once: true }))
      let expired = false
      const sample = (async () => {
        const s = await pressed
        // The first callback that finds the value is the start of the frame drawing it (a frame of
        // the running loop); the one after is the next frame's. On Linux, in a diagnostic run, this
        // end agreed with Chromium's Event Timing presentation time within its 8 ms rounding.
        do { await raf() } while (inp.value !== v && !expired)
        await raf()
        return performance.now() - s
      })()
      console.log('__karui_bench_key__:' + ch)
      const ms = await Promise.race([sample, sleep(drive.frameTimeoutMs).then(() => null)])
      expired = true
      if (ms === null) throw new Error(`keystroke ${k} (${JSON.stringify(ch)}) not drawn within ${drive.frameTimeoutMs} ms (value ${JSON.stringify(inp.value)})`)
      I.typeMs.push(round(ms))
    }
  }

  // Asks the main process (karui-bench's hook in the stage's main) to show() and focus() this
  // window, as a user's click would, and waits up to 3 s for the page to have focus.
  async function focusWindow() {
    console.log('__karui_bench_focus__')
    const until = performance.now() + 3000
    while (!document.hasFocus() && performance.now() < until) await raf()
    return document.hasFocus()
  }

  async function interactive() {
    await sleep(drive.startAfterMs)
    const I = { engine, phase: 'interactive', driveStart: Date.now(), frameMs: [], typeMs: [] }
    try { await driveAndReport(I) } catch (e) {
      // Report what went wrong as itself (with the drive's start, so it is not mistaken for an
      // early drive).
      I.interactiveFail = 'drive: ' + String(e && e.stack || e)
      I.errors = errors()
      await send(I)
    }
  }

  async function driveAndReport(I) {
    const fails = []
    // Whether the page had focus from the start of the drive to its end.
    let focused = await focusWindow()
    if (!focused) fails.push('the window did not get focus within 3 s')
    const lost = () => { focused = false }
    window.addEventListener('blur', lost)
    try { await scroll(I) } catch (e) { fails.push('scroll: ' + (e && e.message || e)) }
    try { await type(I) } catch (e) { fails.push('typing: ' + (e && e.message || e)) }
    window.removeEventListener('blur', lost)
    I.windowActive = focused && document.hasFocus()
    if (fails.length) I.interactiveFail = fails.join('; ')
    I.errors = errors()
    await send(I)
  }

  async function run() {
    for (;;) { await raf(); if (document.querySelectorAll('img').length >= 10) break }
    R.gridSinceLaunch = Date.now() - t0; R.gridSinceNav = Math.round(performance.now())
    R.errors = errors()
    await send(R)
    if (!firstScreenOnly) await interactive()
  }
  run().catch(e => send({ gridSinceLaunch: 0, gridSinceNav: 0, frameMs: [], typeMs: [], errors: 0, ...R, fail: String(e && e.stack || e) }))
})()
