#!/bin/sh
# Rebuilds ../index.html from these parts plus the approved bot-memory-m10 tokens/helpers, lead-structure-m1 css/helpers and lead-structure-m4 css.
D=${MOCKUPS:?set MOCKUPS to the folder that holds the mockup sources}; S=$D/lead-structure-m5/src; M=$D/bot-memory-m10/index.html; M1=$D/lead-structure-m1/src; M4=$D/lead-structure-m4/src
{ cat $S/a-head.html; sed -n 12,225p $M; cat $M1/b-css.html $M4/b-css.html $S/b-css.html $S/c-body.html; sed -n 256,284p $M; sed -n 298p $M; sed -n 1,37p $M1/d-frames.js; cat $S/d-frames.js; } > $D/lead-structure-m5/index.html
