- An idle Nunchiro uses even less CPU: sessions waiting on a settled card and read-only status polls no longer keep the
  core awake at its fast tick rate, delivery and board checks skip empty work while idle, and the window loop backs off
  smoothly without delaying held questions or pending timers.
- Cards and status changes from another Mac over SSH wake open windows right away instead of waiting for the next idle
  refresh tick.
