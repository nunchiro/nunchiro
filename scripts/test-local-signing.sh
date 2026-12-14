#!/bin/sh
# Tests for scripts/local-signing.sh (needs 213, ticket 295). The user's real login keychain is never touched:
# stubbed cases put stub `security`, `codesign` and `openssl` first on PATH with a throwaway HOME and TMPDIR under
# .scratch/ and read the stubs' call log (where `security find-identity` lists the identity only after a stub import
# or when the case says it is already there); the designated-requirement stability case creates and cleans up an
# isolated temporary keychain under .scratch/.
# Usage: scripts/test-local-signing.sh [case ...]   (no case: all). Prints `ok <case>` / `FAIL <case>: why`; exit 1 on a FAIL.
set -u
root=$(cd "$(dirname "$0")/.." && pwd)
script=$root/scripts/local-signing.sh
mkdir -p "$root/.scratch"
fails=0
ID="Nunchiro Local Code Signing"

fail() { echo "FAIL $case: $*"; fails=$((fails + 1)); }

mk() { # fresh sandbox $t: stubs in $t/bin, call log $log, HOME $t/h, TMPDIR $t/tmp, an app bundle $t/App.app
  t=$(mktemp -d "$root/.scratch/local-signing-XXXXXX")
  mkdir -p "$t/bin" "$t/h/Library/Keychains" "$t/tmp" "$t/state" "$t/App.app/Contents"
  : > "$t/App.app/Contents/Info.plist"
  log=$t/calls.log; : > "$log"
  cat > "$t/bin/security" <<'EOF'
#!/bin/sh
echo "security $*" >> "$STUB_LOG"
case "$1" in
find-identity)
  [ -n "${STUB_FIND_EXIT:-}" ] && exit "$STUB_FIND_EXIT"
  echo "Policy: Code Signing"
  if [ -n "${STUB_LISTED:-}" ] || [ -f "$STUB_STATE/imported" ]; then
    echo '  1) 0123456789ABCDEF0123456789ABCDEF01234567 "Nunchiro Local Code Signing" (CSSMERR_TP_NOT_TRUSTED)'
  fi
  echo "     1 identities found" ;;
import)
  [ -f "$2" ] && echo "import-file-present $(basename "$2")" >> "$STUB_LOG"
  touch "$STUB_STATE/imported" ;;
esac
exit 0
EOF
  cat > "$t/bin/codesign" <<'EOF'
#!/bin/sh
echo "codesign $*" >> "$STUB_LOG"
if [ "${1:-}" = "-d" ] && [ -n "${STUB_OUTER_ENT:-}" ]; then
  printf '%s\n' "$STUB_OUTER_ENT"
  exit 0
fi
exit "${STUB_CODESIGN_EXIT:-0}"
EOF
  # openssl stub: writes a placeholder at every -keyout/-out path so the script has real temp files to clean up
  cat > "$t/bin/openssl" <<'EOF'
#!/bin/sh
echo "openssl $*" >> "$STUB_LOG"
[ "$1" = rand ] && { echo deadbeefdeadbeefdeadbeefdeadbeef; exit 0; }
prev=
for a in "$@"; do
  case "$prev" in -keyout|-out) echo "stub key material" > "$a" ;; esac
  prev=$a
done
exit "${STUB_OPENSSL_EXIT:-0}"
EOF
  chmod +x "$t/bin/security" "$t/bin/codesign" "$t/bin/openssl"
}

run() { # run the script in the sandbox; output to $t/out, exit code to $rc
  env PATH="$t/bin:/usr/bin:/bin" HOME="$t/h" TMPDIR="$t/tmp" STUB_LOG="$log" STUB_STATE="$t/state" "$@" > "$t/out" 2>&1
  rc=$?
}

done_case() { rm -rf "$t"; }

install_signs_with_local_identity_when_present() {
  mk
  mkdir -p "$t/App.app/Contents/MacOS"
  : > "$t/App.app/Contents/MacOS/nunchiro-app"
  : > "$t/App.app/Contents/MacOS/nunchiro"
  run STUB_LISTED=1 sh "$script" sign "$t/App.app"
  [ $rc -eq 0 ] || fail "exit $rc: $(cat "$t/out")"
  grep -qE '^codesign --force .*--deep' "$log" && fail "must never use codesign --deep for signing: $(cat "$log")"
  grep -qF "codesign --force --options runtime -s $ID $t/App.app/Contents/MacOS/nunchiro-app" "$log" || fail "outer binary not signed: $(cat "$log")"
  grep -qF "codesign --force --options runtime -s $ID $t/App.app" "$log" || fail "outer bundle not signed with the identity: $(cat "$log")"
  grep -qF "codesign --verify --deep --strict $t/App.app" "$log" || fail "verify step missing: $(cat "$log")"
  grep -q 'codesign .* -s - ' "$log" && fail "also signed ad hoc"
  grep -qF "$ID" "$t/out" || fail "output does not say which identity signed: $(cat "$t/out")"
  done_case
}

install_signs_ad_hoc_without_identity() {
  mk
  mkdir -p "$t/App.app/Contents/MacOS"
  : > "$t/App.app/Contents/MacOS/nunchiro-app"
  run sh "$script" sign "$t/App.app"
  [ $rc -eq 0 ] || fail "exit $rc: $(cat "$t/out")"
  grep -qE '^codesign --force .*--deep' "$log" && fail "must never use codesign --deep for ad-hoc signing: $(cat "$log")"
  grep -qF "codesign --force --options runtime -s - $t/App.app" "$log" || fail "outer bundle not signed ad hoc: $(cat "$log")"
  grep -qF "codesign --verify --deep --strict $t/App.app" "$log" || fail "verify step missing: $(cat "$log")"
  grep -qi 'ad hoc' "$t/out" || fail "output does not say it signed ad hoc: $(cat "$t/out")"
  done_case
}

install_signs_nested_helper_inside_out_with_entitlements() {
  mk
  mkdir -p "$t/App.app/Contents/MacOS" "$t/App.app/Contents/Helpers/Nunchiro Hands.app/Contents/MacOS"
  : > "$t/App.app/Contents/MacOS/nunchiro-app"
  : > "$t/App.app/Contents/MacOS/nunchiro"
  : > "$t/App.app/Contents/Helpers/Nunchiro Hands.app/Contents/Info.plist"
  : > "$t/App.app/Contents/Helpers/Nunchiro Hands.app/Contents/MacOS/Nunchiro Hands"
  run STUB_LISTED=1 sh "$script" sign "$t/App.app"
  [ $rc -eq 0 ] || fail "exit $rc: $(cat "$t/out")"
  grep -qE '^codesign --force .*--deep' "$log" && fail "used --deep for signing: $(cat "$log")"
  helper_bin_line=$(grep -nF -- "--entitlements $root/helper/Hands.entitlements -s $ID $t/App.app/Contents/Helpers/Nunchiro Hands.app/Contents/MacOS/Nunchiro Hands" "$log" | head -1 | cut -d: -f1)
  helper_app_line=$(grep -nF -- "--entitlements $root/helper/Hands.entitlements -s $ID $t/App.app/Contents/Helpers/Nunchiro Hands.app" "$log" | grep -v '/Contents/MacOS/' | head -1 | cut -d: -f1)
  outer_bin_line=$(grep -nF -- "codesign --force --options runtime -s $ID $t/App.app/Contents/MacOS/nunchiro-app" "$log" | head -1 | cut -d: -f1)
  outer_app_line=$(grep -nE -- "^codesign --force --options runtime -s $ID $t/App\.app$" "$log" | head -1 | cut -d: -f1)
  verify_line=$(grep -nF -- "codesign --verify --deep --strict $t/App.app" "$log" | head -1 | cut -d: -f1)
  [ -n "$helper_bin_line" ] || fail "helper binary not signed with Hands.entitlements: $(cat "$log")"
  [ -n "$helper_app_line" ] || fail "helper bundle not signed with Hands.entitlements: $(cat "$log")"
  [ -n "$outer_bin_line" ] || fail "outer binary not signed with 0 entitlements: $(cat "$log")"
  [ -n "$outer_app_line" ] || fail "outer bundle not signed with 0 entitlements: $(cat "$log")"
  [ -n "$verify_line" ] || fail "missing --verify --deep --strict: $(cat "$log")"
  [ "$helper_bin_line" -lt "$helper_app_line" ] && [ "$helper_app_line" -lt "$outer_bin_line" ] && [ "$outer_bin_line" -lt "$outer_app_line" ] && [ "$outer_app_line" -lt "$verify_line" ] ||
    fail "wrong inside-out order (helper_bin=$helper_bin_line helper_app=$helper_app_line outer_bin=$outer_bin_line outer_app=$outer_app_line verify=$verify_line): $(cat "$log")"
  done_case
}

install_fails_when_identity_signing_fails() {
  mk
  run STUB_LISTED=1 STUB_CODESIGN_EXIT=1 sh "$script" sign "$t/App.app"
  [ $rc -ne 0 ] || fail "exit 0 although codesign failed with the identity present"
  grep -q 'codesign .* -s - ' "$log" && fail "fell back to ad hoc after the identity failed"
  grep -qi 'ad hoc' "$t/out" && fail "claims ad hoc signing: $(cat "$t/out")"
  done_case
}

install_fails_when_identity_lookup_fails() {
  mk
  run STUB_FIND_EXIT=1 sh "$script" sign "$t/App.app"
  [ $rc -ne 0 ] || fail "exit 0 although security find-identity failed"
  grep -q '^codesign' "$log" && fail "signed although the identity lookup failed: $(cat "$log")"
  done_case
}

sign_rejects_a_missing_app_folder() {
  mk
  run STUB_LISTED=1 sh "$script" sign "$t/Missing.app"
  [ $rc -ne 0 ] || fail "exit 0 for a missing app folder"
  grep -q '^codesign' "$log" && fail "codesign ran for a missing app folder"
  run sh "$script" sign
  [ $rc -ne 0 ] || fail "exit 0 without an app argument"
  done_case
}

create_script_idempotent_and_leaves_no_key_file() {
  mk
  run sh "$script" create
  [ $rc -eq 0 ] || fail "first create exit $rc: $(cat "$t/out")"
  [ "$(grep -c '^security import' "$log")" -eq 2 ] || fail "expected two imports (key, certificate): $(cat "$log")"
  grep -q '^import-file-present' "$log" || fail "stub import never saw a file, so the cleanup check below proves nothing"
  grep -qE -- 'security import .*k\.pem .*-x( |$)' "$log" || fail "key not imported non-exportable (-x)"
  grep -qE -- 'security import .*k\.pem .*-T /usr/bin/codesign' "$log" || fail "key import not scoped to codesign (-T)"
  grep -q 'add-trusted-cert\|trust-settings\|set-key-partition-list' "$log" && fail "touched trust settings: $(cat "$log")"
  [ -z "$(ls -A "$t/tmp")" ] || fail "key material left behind: $(ls -A "$t/tmp")"
  run sh "$script" create
  [ $rc -eq 0 ] || fail "second create exit $rc: $(cat "$t/out")"
  [ "$(grep -c '^security import' "$log")" -eq 2 ] || fail "second create imported again: $(cat "$log")"
  [ "$(grep -c '^openssl req' "$log")" -eq 1 ] || fail "second create made another key"
  [ -z "$(ls -A "$t/tmp")" ] || fail "key material left behind after second run: $(ls -A "$t/tmp")"
  grep -rqF 'stub key material' "$t/out" && fail "key material printed"
  grep -qE 'pass:|-P [0-9a-f]{32}' "$t/out" && fail "passphrase printed"
  done_case
}

create_passes_no_password_argv() {
  mk
  run sh "$script" create
  [ $rc -eq 0 ] || fail "create exit $rc: $(cat "$t/out")"
  grep -q '^security import' "$log" || fail "no import ran, so the argv check proves nothing"
  # no p12, no password: key and certificate go in as PEM, and nothing in any argv carries a secret
  grep -qE -- ' -P( |$)|pass:|-passout|-passin|pkcs12|-legacy|^openssl rand' "$log" && fail "password or p12 on a command line: $(grep -E -- ' -P( |$)|pass:|-passout|-passin|pkcs12|-legacy|^openssl rand' "$log")"
  grep -qE 'security import .*id\.p12' "$log" && fail "imported a p12"
  done_case
}

sign_refuses_non_bundle() {
  mk
  mkdir "$t/plain"
  run STUB_LISTED=1 sh "$script" sign "$t/plain"
  [ $rc -ne 0 ] || fail "exit 0 for a folder without Contents/Info.plist"
  grep -q 'Info.plist' "$t/out" || fail "message does not name Contents/Info.plist: $(cat "$t/out")"
  grep -q '^codesign' "$log" && fail "codesign ran on a non-bundle"
  done_case
}

create_cleans_up_when_a_step_fails() {
  mk
  run STUB_OPENSSL_EXIT=1 sh "$script" create
  [ $rc -ne 0 ] || fail "exit 0 although openssl failed"
  [ -z "$(ls -A "$t/tmp")" ] || fail "key material left behind after a failure: $(ls -A "$t/tmp")"
  grep -q '^security import' "$log" && fail "imported after openssl failed"
  done_case
}

sign_refuses_outer_entitlements_and_tcc_keys() {
  mk
  mkdir -p "$t/App.app/Contents/MacOS"
  : > "$t/App.app/Contents/MacOS/nunchiro-app"
  run STUB_LISTED=1 STUB_OUTER_ENT="<plist>ent</plist>" sh "$script" sign "$t/App.app"
  [ $rc -ne 0 ] || fail "exit 0 although outer app carried entitlements"
  grep -qi 'unexpected entitlements' "$t/out" || fail "missing outer entitlement refusal: $(cat "$t/out")"

  printf '%s\n' '<key>NSCalendarsFullAccessUsageDescription</key><string>bad</string>' > "$t/App.app/Contents/Info.plist"
  run STUB_LISTED=1 sh "$script" sign "$t/App.app"
  [ $rc -ne 0 ] || fail "exit 0 although outer Info.plist carried TCC usage key"
  grep -qi 'usage keys' "$t/out" || fail "missing outer TCC key refusal: $(cat "$t/out")"
  done_case
}

designated_requirement_stable_across_rebuilds() {
  mk
  mkdir -p "$t/h/Library/Preferences" "$t/h/Library/Keychains"
  kc="$t/h/Library/Keychains/test.keychain-db"
  HOME="$t/h" /usr/bin/security create-keychain -p "testpass" "$kc" >/dev/null 2>&1 || { fail "create-keychain failed"; done_case; return; }
  HOME="$t/h" /usr/bin/security set-keychain-settings -lut 21600 "$kc" >/dev/null 2>&1 || { fail "set-keychain-settings failed"; done_case; return; }
  HOME="$t/h" /usr/bin/security unlock-keychain -p "testpass" "$kc" >/dev/null 2>&1 || { fail "unlock-keychain failed"; done_case; return; }
  HOME="$t/h" /usr/bin/security list-keychains -d user -s "$kc" >/dev/null 2>&1 || { fail "list-keychains failed"; done_case; return; }
  HOME="$t/h" /usr/bin/security default-keychain -d user -s "$kc" >/dev/null 2>&1 || { fail "default-keychain failed"; done_case; return; }
  printf '%s\n' '[req]' 'distinguished_name=dn' 'x509_extensions=ext' 'prompt=no' '[dn]' 'CN=Nunchiro DR Test' '[ext]' \
    'basicConstraints=critical,CA:false' 'keyUsage=critical,digitalSignature' 'extendedKeyUsage=critical,codeSigning' > "$t/c.cnf"
  /usr/bin/openssl req -x509 -newkey rsa:2048 -nodes -keyout "$t/k.pem" -out "$t/c.pem" -days 1 -config "$t/c.cnf" 2>/dev/null || { fail "openssl failed"; done_case; return; }
  sha1=$(/usr/bin/openssl x509 -in "$t/c.pem" -noout -fingerprint -sha1 | sed 's/.*=//; s/://g' | tr 'a-f' 'A-F')
  /usr/bin/openssl pkcs12 -export -inkey "$t/k.pem" -in "$t/c.pem" -out "$t/id.p12" -passout pass:testpass >/dev/null 2>&1 || { fail "pkcs12 export failed"; done_case; return; }
  HOME="$t/h" /usr/bin/security import "$t/id.p12" -k "$kc" -P "testpass" -f pkcs12 -A -T /usr/bin/codesign -T /usr/bin/security >/dev/null 2>&1 || { fail "pkcs12 import failed"; done_case; return; }
  HOME="$t/h" /usr/bin/security set-key-partition-list -S apple-tool:,apple:,codesign: -s -k "testpass" "$kc" >/dev/null 2>&1 || { fail "partition list failed"; done_case; return; }

  make_and_sign() {
    b=$1
    msg=$2
    rm -rf "$b"
    mkdir -p "$b/Contents/MacOS"
    cat > "$b/Contents/Info.plist" <<'PLIST'
<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0"><dict>
<key>CFBundleIdentifier</key><string>dev.nunchiro.app.hands</string>
<key>CFBundleExecutable</key><string>helper</string>
<key>CFBundlePackageType</key><string>APPL</string>
</dict></plist>
PLIST
    printf 'int main(void){return %s;}\n' "$msg" > "$t/main.c"
    /usr/bin/clang "$t/main.c" -o "$b/Contents/MacOS/helper" || return 1
    HOME="$t/h" /usr/bin/codesign --force --options runtime --keychain "$kc" -s "$sha1" "$b/Contents/MacOS/helper" 2>"$t/sign.err" || return 1
    HOME="$t/h" /usr/bin/codesign --force --options runtime --keychain "$kc" -s "$sha1" "$b" 2>"$t/sign.err" || return 1
    HOME="$t/h" /usr/bin/codesign -d -r - "$b" 2>&1 | grep '^designated =>'
  }

  dr1=$(make_and_sign "$t/Build1.app" 0) || { fail "build 1 sign failed: $(cat "$t/sign.err" 2>/dev/null) [ids: $(HOME="$t/h" /usr/bin/security find-identity -p codesigning "$kc" 2>&1)]"; HOME="$t/h" /usr/bin/security delete-keychain "$kc" >/dev/null 2>&1 || true; done_case; return; }
  dr2=$(make_and_sign "$t/Build2.app" 1) || { fail "build 2 sign failed: $(cat "$t/sign.err" 2>/dev/null) [ids: $(HOME="$t/h" /usr/bin/security find-identity -p codesigning "$kc" 2>&1)]"; HOME="$t/h" /usr/bin/security delete-keychain "$kc" >/dev/null 2>&1 || true; done_case; return; }
  HOME="$t/h" /usr/bin/security delete-keychain "$kc" >/dev/null 2>&1 || true
  [ -n "$dr1" ] || fail "empty DR on build 1"
  [ "$dr1" = "$dr2" ] || fail "DR drifted across rebuilds: [$dr1] != [$dr2]"
  done_case
}

all="install_signs_with_local_identity_when_present install_signs_ad_hoc_without_identity install_signs_nested_helper_inside_out_with_entitlements install_fails_when_identity_signing_fails install_fails_when_identity_lookup_fails sign_rejects_a_missing_app_folder create_script_idempotent_and_leaves_no_key_file create_passes_no_password_argv sign_refuses_non_bundle create_cleans_up_when_a_step_fails sign_refuses_outer_entitlements_and_tcc_keys designated_requirement_stable_across_rebuilds"
if [ $# -gt 0 ]; then list=$*; else list=$all; fi
for case in $list; do
  before=$fails
  "$case"
  [ $fails -eq $before ] && echo "ok $case"
done
[ $fails -eq 0 ]
