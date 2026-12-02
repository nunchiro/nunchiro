- An idle Nunchiro uses less CPU: a session that only redraws its status line no longer keeps the core busy, and the
  background checks for triggers and board sources sleep while there is nothing for them to read.
