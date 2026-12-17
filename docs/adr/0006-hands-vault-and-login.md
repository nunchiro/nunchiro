# ADR 0006: Hands Helper-Local Vault, Zero-Knowledge Login, and Verified Handoff

- **Status:** Accepted (2026-12-16)
- **Date:** 2026-12-16

## Context

Desktop automation frequently reaches authentication walls (native app logins, web sign-in screens, and TOTP verification). Asking agents to handle credentials directly would expose plaintext passwords to the LLM, daemon logs, Unix sockets, and web UI processes. Conversely, routing every login without verified destination context risks phishing handoffs where untrusted page text misleads the owner into typing credentials on the wrong origin.

Nunchiro also maintains strict packaging invariants: the outer `Nunchiro.app` carries zero entitlements, and the isolated `Nunchiro Hands.app` helper avoids introducing new macOS entitlements or provisioning profiles that would complicate local builds and distribution.

## Decision

1. **Helper-local Keychain ACL boundary (zero new entitlements):**
   - Optional owner-saved logins and TOTP seeds are stored exclusively by `Nunchiro Hands.app` as `kSecClassGenericPassword` items under service `<helper bundle id>.vault` (separating RC and release builds by bundle identifier), using the helper code-signature ACL pattern already established in `crates/nunchiro-core/src/start_secrets.rs`.
   - This avoids the Data Protection Keychain and requires zero new entitlements in `helper/Hands.entitlements` and zero provisioning profiles.
   - Items are non-synchronizable (excluded from iCloud Keychain), excluded from bot export/templates, and scoped strictly to Nunchiro's own service name; the helper never reads third-party password managers, browser stores, or unrelated OS Keychain items.
   - All vault management operations are strictly Mac-window-only (`OwnerAccess::WindowOnly`).

2. **Zero plaintext outside the helper (Nunchiro boundary):**
   - No Nunchiro process except the helper, and no model request, log or socket made by Nunchiro, contains the plaintext. The target app or page receives it.
   - Plaintext passwords, session secrets, and TOTP seeds never enter `nunchiro-core`, `nunchiro-wire` (whose request/reply types derive `Debug`), the Unix socket, the Tauri/React web process, crash diagnostics, logs, or any LLM context.
   - `nunchiro-core` reads metadata only (opaque handle, display name, bound place, and whether TOTP is configured), asks for it each time and stores none of it. It goes to the window on this Mac only.
   - Secret entry uses a native helper `NSPanel` with `NSSecureTextField`. The composer gets one line that names the app (`🔒 Password for <app>`), without the owner's name for the sign-in and without its handle: neither is of use to an agent. The panel refuses a name that gives away the password or the code key.
   - Credential fill writes directly into a live `AXSecureTextField` via `AXUIElementSetAttributeValue`, with zero keystroke-synthesis (`CGEvent`) or clipboard fallbacks. Personal browsers always fall back to manual owner takeover.
   - TOTP codes (RFC 6238, calculated locally in the helper via CryptoKit) follow the same secure-field boundary by default. A plain text code field never gets a code by itself. It gets one only with the owner's click for exactly that field, under the rules of section 6, or the owner reads or copies the code from the helper's own panel.

3. **Honest security boundary disclosures:**
   - **Swift `CFString` memory lifetime:** Helper secret buffers wipe their own backing storage on drop, but `AXUIElementSetAttributeValue` requires passing a `CFString`, whose heap allocation persists until Cocoa/CoreFoundation releases and reuses it. This boundary defends against cross-process and agent/core/log exposure, not against a compromised local macOS user account or the target application itself.
   - **Code-level Touch ID check:** Prompting via `LAContext.evaluatePolicy(.deviceOwnerAuthentication)` before inspecting, editing, or first using a vault item in a helper run is an in-process helper check rather than a hardware-sealed Keychain access-control item. Migrating to hardware-sealed storage later remains isolated behind the helper vault module.
   - **Concealed clipboard copy panel local-process visibility:** When the owner uses the helper's concealed copy panel for a one-time code, writing to `NSPasteboard` with `.currentHostOnly` and concealed/transient markers prevents Universal Clipboard sync and well-behaved clipboard history tools, and auto-clears after 30 s, but any local process running as the same macOS user can still read the pasteboard during that window. The panel therefore also displays the code directly so the owner can type it without using the clipboard.

4. **Verified-origin handoff (`VerifiedPlace`):**
   - Every sign-in handoff card, credential fill confirmation, native secret sheet, and in-app browser hand-back banner displays a helper- or app-verified destination (`VerifiedPlace`: verified app signature or exact HTTPS origin from both inner and outer `AXWebArea.AXURL`, with punycode/confusable warnings for non-ASCII IDNs) prominently at the top.
   - Agent-supplied notes appear only as bounded secondary text and can never name the destination or select a credential for another origin. Unverified, non-HTTPS, or mismatched-frame origins disable credential fill and fail closed to manual takeover.

5. **Persistent taint and capture fence:**
   - Before any credential fill or manual sign-in takeover begins, Nunchiro writes a secret-free marker, `hands-signin-taint.json`, in its home folder. The marker names one process by its process id and its start time, the app and its signing team, and holds at most a salted fingerprint of the form. When the marker cannot be written, the sign-in does not start.
   - After the marker is on disk, the helper stops the live picture, lets every screenshot and witness picture that is on its way finish, and confirms this. The owner is told to type only after that confirmation. `NSWindow.SharingType.none` is defense-in-depth, never the sole barrier.
   - While the marker holds, it covers all windows of that process: snapshots show no field value, no text, no window title, no name of a row or a tab, and no hash of any of these, every act that could reveal or copy the secret is refused, and there is no screenshot, live picture or witness picture. A picture from any app needs a helper that knows these rules (protocol 3 or newer).
   - Every read of an app and every act in it carries a ticket that the marker ends: what still waits for the helper does not start, what comes late is refused, and an answer or a picture from before is dropped, also when the marker is gone again by then.
   - The marker never ends on a timer, when the helper exits or restarts, when the core restarts, or when the owner hands the app back. It ends only when (a) the process has exited, judged by process id and start time together, so that a reused process id neither ends nor inherits a marker; (b) the helper proves that the sign-in form is gone and that no value of it is left in the process, which needs a form with a password field, only one such form during the takeover, every window of the process listed and read to its end, and neither a browser nor a window with tabs, because a tab that does not show is not listed; or (c) the owner selects "Clear sign-in lock" in the Nunchiro window on this Mac.
   - **What the marker cannot do:** an older Nunchiro core, from before this marker, cannot be protected by it, because it does not know the file. When the owner goes back to such a version while an app is still signed in on screen, that version reads and pictures the app as before. Quit the app, or finish the sign-in and leave its page, before you go back to an older version.

6. **How a saved sign-in is filled:**
   - **One rule:** `nunchiro_safety::secret::decide_fill` is the only place that allows a fill. It returns a permit that no other code can make, and only when every fact holds: the app is not a browser and the owner did not let agents use it as one; the page, if there is one, is in an Electron app and its form and the page around it have the same `https` address; the field is an `AXSecureTextField`; the item belongs to this app, this signing team and this address; the owner confirmed; and the marker of section 5 is written.
   - **The session names a field, never an item.** It gets no list, no label and no id. The owner picks on a card, in the window on this Mac only.
   - **One click for one attempt:** the owner's click for a password also covers the code of the same sign-in that comes after it, once. A click for a code covers nothing more. The click holds for two minutes from the moment it was made, with the wait for Touch ID, for its own fill too. It is bound to the session, its steering epoch, the app and the address. A stop, Esc, a takeover, a new message, another address or the next click ends it. There is no setting that fills without a click.
   - **Order:** everything is read again after the click; then the marker is written, the live picture ends and every view of the app is dropped; only then does the helper write, once. Right before the write, with the focus and the cursor already in place, the helper reads the field, its names, its window, the address and the time once more. The marker goes again only when it is certain that nothing was written.
   - **Electron now:** whether an app is built with Electron is read from the running app for each fill, never from what was true when the app was added.
   - **Frames:** every page between the field and the window counts. One that cannot be read, or one from another address, ends the fill, also when the innermost and the outermost page are the same.
   - **Focus first:** a SwiftUI password field ignores a value that is set while it has no focus, so the helper sets the focus through accessibility before it writes. It never types keys.
   - **Web pages in other apps:** in a `WKWebView`, a page that keeps its own state (React and similar) drops a value that accessibility sets, at its next render. Such pages are never filled; the owner signs in by hand. After each fill the helper compares the length of what the field shows, and an app that did not keep the value is reported as such.
   - **A code field that is not secure** gets nothing by itself. It needs an empty field of one line that is not for a search, a message or a payment, and the owner's own click, "Put the code here", for exactly that field. A value that cannot be read does not count as empty. The marker of such a fill names no form, because the code can stay on the screen as text when its field is gone: it ends with the process or with "Clear sign-in lock". The other way is the helper's code panel while the owner has the app.
   - **One code, one use:** the helper records the time step of a code before it uses the code. With less than 5 seconds left it waits for the next one.

7. **What the vault cannot do:**
   - The Keychain hands out a `CFData` and AppKit's password field keeps its own string. Both live in the helper's memory until the system frees them, as the `CFString` of section 3 does.
   - Items are in the login keychain file of this user and in no other, whatever the default keychain is. They open only for a helper signed by the team that the release build has compiled in, at the place where it was when it saved them. A build without such a signature, or one that was made by hand, gets an error and never a system dialog. After the app is moved, delete the saved sign-ins and save them again.
   - The name, the place and the dates of an item are in an attribute of it, so a list opens no secret. Any program of the same user can read such an attribute without a question. The password and the code key are in the protected part, with a second copy of the attribute that must match.
   - One item that is damaged, or that another program changed, stops the list, so that it is never silently left out; "Delete all" still works.
   - A delete that gave no answer is told as uncertain, and the window reads the list again.
   - After a fill the agent cannot press the sign-in button, because the app is locked for it. The owner presses it.

## Consequences

- Agents can request authenticated workflows without ever observing credentials, while owners retain verified destination visibility and manual takeover as the default path.
- Helper code stays self-contained with zero new entitlements, and a future move to hardware-sealed Keychain storage requires changes only inside the helper vault boundary.
- The vault came after the owner accepted this ADR; the verified-origin banners and the persistent marker came before it.
- Saved sign-ins are deleted with "Delete all" in Settings or with the command in `docs/first-run.md`. Removing the app alone leaves them in the login keychain.
- A sign-in that is filled without a click, for a run that nobody watches, is not part of this decision.
