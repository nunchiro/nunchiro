import AppKit
import ApplicationServices
import CryptoKit
import Foundation

/// Status of an AX attribute read, separating benign absence from truncating AX errors.
enum AXAttrStatus: Equatable {
    case ok
    case absent
    case error
}

struct AXAttrResult<T> {
    let value: T?
    let status: AXAttrStatus

    static var absent: AXAttrResult<T> { AXAttrResult(value: nil, status: .absent) }
    static var error: AXAttrResult<T> { AXAttrResult(value: nil, status: .error) }
}

/// Batched non-value metadata read in a single `AXUIElementCopyMultipleAttributeValues` IPC call.
/// NEVER requests `kAXValueAttribute` so password bytes from secure fields are never copied across IPC.
struct BatchedNodeAttrs {
    let role: AXAttrResult<String>
    let subrole: AXAttrResult<String>
    let title: AXAttrResult<String>
    let description: AXAttrResult<String>
    let help: AXAttrResult<String>
    let identifier: AXAttrResult<String>
    let placeholder: AXAttrResult<String>
    let enabled: AXAttrResult<Bool>
    let selected: AXAttrResult<Bool>
    let expanded: AXAttrResult<Bool>
    let focused: AXAttrResult<Bool>
    let frame: CGRect?
    let url: AXAttrResult<String>
    let cmdChar: AXAttrResult<String>
    let cmdModifiers: AXAttrResult<Int>
    let hasReadError: Bool

    /// Scopes attribute read-error tracking so irrelevant attribute errors (e.g. `cmdChar` on a
    /// plain button or `url` on a checkbox) do not mark clean windows `partial`.
    static func computeHasReadError(
        role: AXAttrResult<String>,
        subrole: AXAttrResult<String>,
        title: AXAttrResult<String>,
        description: AXAttrResult<String>,
        help: AXAttrResult<String>,
        identifier: AXAttrResult<String>,
        placeholder: AXAttrResult<String>,
        selected: AXAttrResult<Bool>,
        url: AXAttrResult<String>,
        cmdChar: AXAttrResult<String>,
        cmdModifiers: AXAttrResult<Int>
    ) -> Bool {
        if role.status == .error
            || subrole.status == .error
            || title.status == .error
            || description.status == .error
            || help.status == .error
            || identifier.status == .error
            || placeholder.status == .error
            || selected.status == .error
        {
            return true
        }
        let r = role.value ?? ""
        if (r == "AXMenuItem" || r == "AXMenuBarItem" || r == "AXMenuButton")
            && (cmdChar.status == .error || cmdModifiers.status == .error)
        {
            return true
        }
        if (r == "AXLink" || r == "AXWebArea" || r == "AXTextField" || r == "AXComboBox" || r == "AXGroup")
            && url.status == .error
        {
            return true
        }
        return false
    }
}

/// Minimal read-only Accessibility node protocol shared by live `AXUIElement` trees
/// (`RealAXNode`) and offline JSON fixture trees (`JSONAXNode`) exercised by `--self-test`.
protocol AXNode {
    func belongsToPid(_ expectedPid: pid_t) -> Bool
    func readBatchedAttrs() -> BatchedNodeAttrs
    func stringAttributeWithStatus(_ attr: String) -> (String?, AXAttrStatus)
    func displayValueWithStatus(role: String, maxLen: Int) -> (String?, AXAttrStatus)
    func rawValueWithStatus(role: String, maxBytes: Int) -> (value: String?, status: AXAttrStatus, truncated: Bool)
    func secureFieldIsFilled() -> Bool?
    func frame() -> CGRect?
    func childrenWithStatus() -> ([any AXNode], AXAttrStatus)
    func visibleOrAllChildrenWithStatus() -> ([any AXNode], AXAttrStatus)
    func parentNode() -> (any AXNode)?
    func linkedLabelTextWithStatus(expectedPid: pid_t) -> (String?, AXAttrStatus)
    func defaultButton() -> (any AXNode)?
    func cancelButton() -> (any AXNode)?
    func closeButton() -> (any AXNode)?
    func isEditedWithStatus() -> (Bool, AXAttrStatus)
    func isEqualNode(_ other: any AXNode) -> Bool
    func hashNode(into hasher: inout Hasher)
}

/// Hashable identity wrapper over `any AXNode` for exact Pass A / Pass B deduplication.
struct AXNodeRef: Hashable {
    let node: any AXNode

    static func == (lhs: AXNodeRef, rhs: AXNodeRef) -> Bool {
        lhs.node.isEqualNode(rhs.node)
    }

    func hash(into hasher: inout Hasher) {
        node.hashNode(into: &hasher)
    }
}

extension AXNode {
    func stringAttribute(_ attr: String) -> String? {
        stringAttributeWithStatus(attr).0
    }

    func displayValueWithStatus(role: String) -> (String?, AXAttrStatus) {
        displayValueWithStatus(role: role, maxLen: 500)
    }

    func linkedLabelText(expectedPid: pid_t) -> String? {
        linkedLabelTextWithStatus(expectedPid: expectedPid).0
    }

    func isEdited() -> Bool {
        isEditedWithStatus().0
    }
}

/// Live `AXUIElement` adapter implementing `AXNode` via batched `AXUIElementCopyMultipleAttributeValues`.
struct RealAXNode: AXNode {
    let element: AXUIElement
    let timeoutSeconds: Float

    /// Ordered metadata attributes fetched in a single batched IPC call (zero `kAXValueAttribute`).
    private static let batchedMetadataAttrs: [String] = [
        kAXRoleAttribute,
        kAXSubroleAttribute,
        kAXTitleAttribute,
        kAXDescriptionAttribute,
        kAXHelpAttribute,
        kAXIdentifierAttribute,
        kAXPlaceholderValueAttribute,
        kAXEnabledAttribute,
        kAXSelectedAttribute,
        kAXExpandedAttribute,
        kAXFocusedAttribute,
        kAXPositionAttribute,
        kAXSizeAttribute,
        kAXURLAttribute,
        kAXMenuItemCmdCharAttribute,
        kAXMenuItemCmdModifiersAttribute,
    ]
    private static let batchedMetadataCFAttrs: CFArray = batchedMetadataAttrs as CFArray

    private static func mapStatus(_ err: AXError) -> AXAttrStatus {
        switch err {
        case .success:
            return .ok
        case .noValue, .attributeUnsupported:
            return .absent
        default:
            return .error
        }
    }

    private static func decodeBatchSlot(_ raw: AnyObject?) -> (AnyObject?, AXAttrStatus) {
        guard let raw else { return (nil, .absent) }
        if CFGetTypeID(raw) == AXValueGetTypeID() {
            let axVal = raw as! AXValue
            if AXValueGetType(axVal) == .axError {
                var code: AXError = .success
                AXValueGetValue(axVal, .axError, &code)
                return (nil, mapStatus(code))
            }
        }
        return (raw, .ok)
    }

    private static func decodeString(_ raw: AnyObject?) -> AXAttrResult<String> {
        let (val, st) = decodeBatchSlot(raw)
        guard st == .ok, let val else { return AXAttrResult(value: nil, status: st) }
        if let s = val as? String { return AXAttrResult(value: s, status: .ok) }
        if let u = val as? URL { return AXAttrResult(value: u.absoluteString, status: .ok) }
        if let nsu = val as? NSURL, let s = nsu.absoluteString {
            return AXAttrResult(value: s, status: .ok)
        }
        return AXAttrResult(value: nil, status: .absent)
    }

    private static func decodeBool(_ raw: AnyObject?) -> AXAttrResult<Bool> {
        let (val, st) = decodeBatchSlot(raw)
        guard st == .ok, let val else { return AXAttrResult(value: nil, status: st) }
        if let b = val as? Bool { return AXAttrResult(value: b, status: .ok) }
        if let n = val as? NSNumber { return AXAttrResult(value: n.boolValue, status: .ok) }
        return AXAttrResult(value: nil, status: .absent)
    }

    private static func decodeInt(_ raw: AnyObject?) -> AXAttrResult<Int> {
        let (val, st) = decodeBatchSlot(raw)
        guard st == .ok, let val else { return AXAttrResult(value: nil, status: st) }
        if let i = val as? Int { return AXAttrResult(value: i, status: .ok) }
        if let n = val as? NSNumber { return AXAttrResult(value: n.intValue, status: .ok) }
        return AXAttrResult(value: nil, status: .absent)
    }

    private static func decodeFrame(posRaw: AnyObject?, sizeRaw: AnyObject?) -> CGRect? {
        let (pObj, pSt) = decodeBatchSlot(posRaw)
        let (sObj, sSt) = decodeBatchSlot(sizeRaw)
        guard pSt == .ok, sSt == .ok, let p = pObj, let s = sObj,
              CFGetTypeID(p) == AXValueGetTypeID(),
              CFGetTypeID(s) == AXValueGetTypeID() else {
            return nil
        }
        var pt = CGPoint.zero
        var sz = CGSize.zero
        guard AXValueGetValue(p as! AXValue, .cgPoint, &pt),
              AXValueGetValue(s as! AXValue, .cgSize, &sz) else {
            return nil
        }
        return CGRect(origin: pt, size: sz)
    }

    func belongsToPid(_ expectedPid: pid_t) -> Bool {
        var pid: pid_t = 0
        return AXUIElementGetPid(element, &pid) == .success && pid == expectedPid
    }

    func readBatchedAttrs() -> BatchedNodeAttrs {
        AXUIElementSetMessagingTimeout(element, timeoutSeconds)
        var valuesRef: CFArray?
        let err = AXUIElementCopyMultipleAttributeValues(
            element,
            Self.batchedMetadataCFAttrs,
            AXCopyMultipleAttributeOptions(rawValue: 0),
            &valuesRef
        )
        guard err == .success, let arr = valuesRef as? [AnyObject], arr.count == Self.batchedMetadataAttrs.count else {
            return BatchedNodeAttrs(
                role: .error, subrole: .error, title: .error, description: .error,
                help: .error, identifier: .error, placeholder: .error,
                enabled: .error, selected: .error, expanded: .error, focused: .error,
                frame: nil, url: .error, cmdChar: .error, cmdModifiers: .error,
                hasReadError: true
            )
        }
        let role = Self.decodeString(arr[0])
        let subrole = Self.decodeString(arr[1])
        let title = Self.decodeString(arr[2])
        let description = Self.decodeString(arr[3])
        let help = Self.decodeString(arr[4])
        let identifier = Self.decodeString(arr[5])
        let placeholder = Self.decodeString(arr[6])
        let enabled = Self.decodeBool(arr[7])
        let selected = Self.decodeBool(arr[8])
        let expanded = Self.decodeBool(arr[9])
        let focused = Self.decodeBool(arr[10])
        let rect = Self.decodeFrame(posRaw: arr[11], sizeRaw: arr[12])
        let url = Self.decodeString(arr[13])
        let cmdChar = Self.decodeString(arr[14])
        let cmdModifiers = Self.decodeInt(arr[15])
        let anyErr = BatchedNodeAttrs.computeHasReadError(
            role: role,
            subrole: subrole,
            title: title,
            description: description,
            help: help,
            identifier: identifier,
            placeholder: placeholder,
            selected: selected,
            url: url,
            cmdChar: cmdChar,
            cmdModifiers: cmdModifiers
        )
        return BatchedNodeAttrs(
            role: role,
            subrole: subrole,
            title: title,
            description: description,
            help: help,
            identifier: identifier,
            placeholder: placeholder,
            enabled: enabled,
            selected: selected,
            expanded: expanded,
            focused: focused,
            frame: rect,
            url: url,
            cmdChar: cmdChar,
            cmdModifiers: cmdModifiers,
            hasReadError: anyErr
        )
    }

    func stringAttributeWithStatus(_ attr: String) -> (String?, AXAttrStatus) {
        AXUIElementSetMessagingTimeout(element, timeoutSeconds)
        var value: CFTypeRef?
        let err = AXUIElementCopyAttributeValue(element, attr as CFString, &value)
        if err == .success {
            if let s = value as? String { return (s, .ok) }
            if let u = value as? URL { return (u.absoluteString, .ok) }
            if let nsu = value as? NSURL { return (nsu.absoluteString, .ok) }
        }
        return (nil, Self.mapStatus(err))
    }

    func rawValueWithStatus(role: String, maxBytes: Int) -> (value: String?, status: AXAttrStatus, truncated: Bool) {
        AXUIElementSetMessagingTimeout(element, timeoutSeconds)
        var value: CFTypeRef?
        let err = AXUIElementCopyAttributeValue(element, kAXValueAttribute as CFString, &value)
        let status = Self.mapStatus(err)
        guard err == .success, let raw = value else {
            return (nil, status, false)
        }
        if let s = raw as? String {
            if maxBytes > 0 && s.utf8.count > maxBytes {
                return (String(s.utf8.prefix(maxBytes)) ?? String(s.prefix(maxBytes)), status, true)
            }
            return (s, status, false)
        }
        if let b = raw as? Bool {
            return (b ? "on" : "off", status, false)
        }
        if let n = raw as? NSNumber {
            if role == "AXCheckBox" || role == "AXRadioButton" {
                return (n.boolValue ? "on" : "off", status, false)
            }
            let str = n.stringValue
            if maxBytes > 0 && str.utf8.count > maxBytes {
                return (String(str.prefix(maxBytes)), status, true)
            }
            return (str, status, false)
        }
        return (nil, status, false)
    }

    func displayValueWithStatus(role: String, maxLen: Int) -> (String?, AXAttrStatus) {
        let (val, st, _) = rawValueWithStatus(role: role, maxBytes: 4 * 1024 * 1024)
        guard let val else { return (nil, st) }
        if val.utf8.count <= maxLen {
            return (val, st)
        }
        return (String(val.prefix(maxLen)), st)
    }

    /// Checks whether a secure field is non-empty without EVER requesting `kAXValueAttribute`.
    /// Returns `nil` when `kAXNumberOfCharactersAttribute` is unavailable (filled state unknown).
    func secureFieldIsFilled() -> Bool? {
        AXUIElementSetMessagingTimeout(element, timeoutSeconds)
        var countRef: CFTypeRef?
        if AXUIElementCopyAttributeValue(element, kAXNumberOfCharactersAttribute as CFString, &countRef) == .success,
           let n = countRef as? NSNumber
        {
            return n.intValue > 0
        }
        return nil
    }

    func frame() -> CGRect? {
        AXUIElementSetMessagingTimeout(element, timeoutSeconds)
        var valuesRef: CFArray?
        let attrs: CFArray = [kAXPositionAttribute, kAXSizeAttribute] as CFArray
        let err = AXUIElementCopyMultipleAttributeValues(
            element,
            attrs,
            AXCopyMultipleAttributeOptions(rawValue: 0),
            &valuesRef
        )
        guard err == .success, let arr = valuesRef as? [AnyObject], arr.count == 2 else {
            return nil
        }
        return Self.decodeFrame(posRaw: arr[0], sizeRaw: arr[1])
    }

    func childrenWithStatus() -> ([any AXNode], AXAttrStatus) {
        AXUIElementSetMessagingTimeout(element, timeoutSeconds)
        var raw: CFTypeRef?
        let err = AXUIElementCopyAttributeValue(element, kAXChildrenAttribute as CFString, &raw)
        let status = Self.mapStatus(err)
        guard err == .success, let list = raw as? [AXUIElement] else {
            return ([], status)
        }
        return (list.map { RealAXNode(element: $0, timeoutSeconds: timeoutSeconds) }, status)
    }

    /// Prefers `AXVisibleChildren` or `AXVisibleRows` when exposed and non-empty so large
    /// virtualized lists (e.g., Finder) inspect on-screen items first.
    func visibleOrAllChildrenWithStatus() -> ([any AXNode], AXAttrStatus) {
        AXUIElementSetMessagingTimeout(element, timeoutSeconds)
        for attr in [kAXVisibleChildrenAttribute, kAXVisibleRowsAttribute] {
            var raw: CFTypeRef?
            let err = AXUIElementCopyAttributeValue(element, attr as CFString, &raw)
            if err == .success, let list = raw as? [AXUIElement], !list.isEmpty {
                return (list.map { RealAXNode(element: $0, timeoutSeconds: timeoutSeconds) }, .ok)
            }
        }
        return childrenWithStatus()
    }

    func parentNode() -> (any AXNode)? {
        AXUIElementSetMessagingTimeout(element, timeoutSeconds)
        var raw: CFTypeRef?
        guard AXUIElementCopyAttributeValue(element, kAXParentAttribute as CFString, &raw) == .success,
              let p = raw,
              CFGetTypeID(p) == AXUIElementGetTypeID() else {
            return nil
        }
        return RealAXNode(element: p as! AXUIElement, timeoutSeconds: timeoutSeconds)
    }

    /// Resolves linked label text strictly from `AXTitleUIElement` then `AXLabelUIElements`,
    /// propagating AX read errors instead of silently returning nil.
    func linkedLabelTextWithStatus(expectedPid: pid_t) -> (String?, AXAttrStatus) {
        AXUIElementSetMessagingTimeout(element, timeoutSeconds)
        var sawError = false
        var titleElRef: CFTypeRef?
        let titleErr = AXUIElementCopyAttributeValue(element, kAXTitleUIElementAttribute as CFString, &titleElRef)
        let titleStatus = Self.mapStatus(titleErr)
        if titleStatus == .error {
            sawError = true
        } else if titleErr == .success,
                  let el = titleElRef,
                  CFGetTypeID(el) == AXUIElementGetTypeID()
        {
            let node = RealAXNode(element: el as! AXUIElement, timeoutSeconds: timeoutSeconds)
            if !node.belongsToPid(expectedPid) {
                sawError = true
            } else {
                let (text, st) = Self.extractLabelFromNode(node)
                if st == .error { sawError = true }
                if let text, !text.isEmpty {
                    return (text, sawError ? .error : .ok)
                }
            }
        }
        var labelElsRef: CFTypeRef?
        let labelErr = AXUIElementCopyAttributeValue(element, "AXLabelUIElements" as CFString, &labelElsRef)
        let labelStatus = Self.mapStatus(labelErr)
        if labelStatus == .error {
            sawError = true
        } else if labelErr == .success,
                  let list = labelElsRef as? [AXUIElement]
        {
            var parts: [String] = []
            for el in list.prefix(4) {
                let node = RealAXNode(element: el, timeoutSeconds: timeoutSeconds)
                if !node.belongsToPid(expectedPid) {
                    sawError = true
                    continue
                }
                let (text, st) = Self.extractLabelFromNode(node)
                if st == .error { sawError = true }
                if let text, !text.isEmpty {
                    parts.append(text)
                }
            }
            if !parts.isEmpty {
                return (parts.joined(separator: " "), sawError ? .error : .ok)
            }
        }
        return (nil, sawError ? .error : .absent)
    }

    private static func extractLabelFromNode(_ node: RealAXNode) -> (String?, AXAttrStatus) {
        let attrs = node.readBatchedAttrs()
        if attrs.hasReadError {
            return (nil, .error)
        }
        let lowRole = HandsPolicy.asciiLower(attrs.role.value ?? "")
        let lowSub = HandsPolicy.asciiLower(attrs.subrole.value ?? "")
        if AXEngine.secureRoleTokens.contains(lowRole) || AXEngine.secureRoleTokens.contains(lowSub) {
            return (nil, .absent)
        }
        if let t = attrs.title.value, !t.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty {
            return (AXEngine.cleanAndRedactText(t, maxLen: 200), .ok)
        }
        if let d = attrs.description.value, !d.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty {
            return (AXEngine.cleanAndRedactText(d, maxLen: 200), .ok)
        }
        if AXEngine.staticTextRoles.contains(attrs.role.value ?? "") {
            let (v, st) = node.displayValueWithStatus(role: attrs.role.value ?? "", maxLen: 4096)
            if st == .error { return (nil, .error) }
            if let v, !v.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty {
                return (AXEngine.cleanAndRedactText(v, maxLen: 200), .ok)
            }
        }
        return (nil, .absent)
    }

    func defaultButton() -> (any AXNode)? {
        AXUIElementSetMessagingTimeout(element, timeoutSeconds)
        var raw: CFTypeRef?
        guard AXUIElementCopyAttributeValue(element, kAXDefaultButtonAttribute as CFString, &raw) == .success,
              let btn = raw,
              CFGetTypeID(btn) == AXUIElementGetTypeID() else {
            return nil
        }
        return RealAXNode(element: btn as! AXUIElement, timeoutSeconds: timeoutSeconds)
    }

    func cancelButton() -> (any AXNode)? {
        AXUIElementSetMessagingTimeout(element, timeoutSeconds)
        var raw: CFTypeRef?
        guard AXUIElementCopyAttributeValue(element, kAXCancelButtonAttribute as CFString, &raw) == .success,
              let btn = raw,
              CFGetTypeID(btn) == AXUIElementGetTypeID() else {
            return nil
        }
        return RealAXNode(element: btn as! AXUIElement, timeoutSeconds: timeoutSeconds)
    }

    func closeButton() -> (any AXNode)? {
        AXUIElementSetMessagingTimeout(element, timeoutSeconds)
        var raw: CFTypeRef?
        guard AXUIElementCopyAttributeValue(element, kAXCloseButtonAttribute as CFString, &raw) == .success,
              let btn = raw,
              CFGetTypeID(btn) == AXUIElementGetTypeID() else {
            return nil
        }
        return RealAXNode(element: btn as! AXUIElement, timeoutSeconds: timeoutSeconds)
    }

    func isEditedWithStatus() -> (Bool, AXAttrStatus) {
        AXUIElementSetMessagingTimeout(element, timeoutSeconds)
        var raw: CFTypeRef?
        let err = AXUIElementCopyAttributeValue(element, "AXEdited" as CFString, &raw)
        let status = Self.mapStatus(err)
        if status == .error {
            // Fail closed on AX read error: treat window as edited so Close cannot be Safe.
            return (true, .error)
        }
        guard status == .ok, let val = raw else {
            return (false, .absent)
        }
        if let b = val as? Bool { return (b, .ok) }
        if let n = val as? NSNumber { return (n.boolValue, .ok) }
        return (true, .error)
    }

    func isEqualNode(_ other: any AXNode) -> Bool {
        guard let rhs = other as? RealAXNode else { return false }
        return CFEqual(element, rhs.element)
    }

    func hashNode(into hasher: inout Hasher) {
        hasher.combine(CFHash(element))
    }
}

/// Decodable JSON representation of a fixture AX tree node under `helper/Fixtures/`.
struct JSONAXFixture: Decodable {
    let bundleId: String
    let teamId: String
    let windowTitle: String
    let pid: Int32
    let root: JSONAXNodeData

    enum CodingKeys: String, CodingKey {
        case bundleId = "bundle_id"
        case teamId = "team_id"
        case windowTitle = "window_title"
        case pid
        case root
    }
}

struct JSONAXNodeData: Decodable {
    let id: String?
    let pid: Int32?
    let role: String
    let subrole: String?
    let title: String?
    let description: String?
    let help: String?
    let identifier: String?
    let placeholder: String?
    let value: String?
    let url: String?
    let enabled: Bool?
    let selected: Bool?
    let expanded: Bool?
    let focused: Bool?
    let edited: Bool?
    let cmdChar: String?
    let cmdModifiers: Int?
    let frame: [Double]?
    let defaultButtonId: String?
    let cancelButtonId: String?
    let closeButtonId: String?
    let titleUIElementId: String?
    let labelUIElementIds: [String]?
    let axError: Bool?
    let attrErrors: [String]?
    let children: [JSONAXNodeData]?
    let visibleChildren: [JSONAXNodeData]?

    enum CodingKeys: String, CodingKey {
        case id, pid, role, subrole, title, description, help, identifier, placeholder
        case value, url, enabled, selected, expanded, focused, edited, frame, children
        case cmdChar = "cmd_char"
        case cmdModifiers = "cmd_modifiers"
        case defaultButtonId = "default_button_id"
        case cancelButtonId = "cancel_button_id"
        case closeButtonId = "close_button_id"
        case titleUIElementId = "title_ui_element_id"
        case labelUIElementIds = "label_ui_element_ids"
        case axError = "ax_error"
        case attrErrors = "attr_errors"
        case visibleChildren = "visible_children"
    }

    init(
        id: String?, pid: Int32?, role: String, subrole: String?, title: String?,
        description: String?, help: String?, identifier: String?, placeholder: String?,
        value: String?, url: String?, enabled: Bool?, selected: Bool?, expanded: Bool?,
        focused: Bool?, edited: Bool?, cmdChar: String?, cmdModifiers: Int?,
        frame: [Double]?, defaultButtonId: String?, cancelButtonId: String?,
        closeButtonId: String?, titleUIElementId: String?, labelUIElementIds: [String]?,
        axError: Bool?, attrErrors: [String]? = nil, children: [JSONAXNodeData]?,
        visibleChildren: [JSONAXNodeData]?
    ) {
        self.id = id
        self.pid = pid
        self.role = role
        self.subrole = subrole
        self.title = title
        self.description = description
        self.help = help
        self.identifier = identifier
        self.placeholder = placeholder
        self.value = value
        self.url = url
        self.enabled = enabled
        self.selected = selected
        self.expanded = expanded
        self.focused = focused
        self.edited = edited
        self.cmdChar = cmdChar
        self.cmdModifiers = cmdModifiers
        self.frame = frame
        self.defaultButtonId = defaultButtonId
        self.cancelButtonId = cancelButtonId
        self.closeButtonId = closeButtonId
        self.titleUIElementId = titleUIElementId
        self.labelUIElementIds = labelUIElementIds
        self.axError = axError
        self.attrErrors = attrErrors
        self.children = children
        self.visibleChildren = visibleChildren
    }
}

/// Offline JSON-tree test adapter implementing `AXNode` without requiring live Accessibility access.
final class JSONAXNode: AXNode {
    let id: String?
    let pid: pid_t
    let role: String
    let subrole: String?
    let title: String?
    let axDescription: String?
    let help: String?
    let identifier: String?
    let placeholder: String?
    let value: String?
    let url: String?
    let enabled: Bool?
    let selected: Bool?
    let expanded: Bool?
    let focused: Bool?
    let edited: Bool
    let cmdChar: String?
    let cmdModifiers: Int?
    let rect: CGRect?
    let defaultButtonId: String?
    let cancelButtonId: String?
    let closeButtonId: String?
    let titleUIElementId: String?
    let labelUIElementIds: [String]
    let axError: Bool
    let attrErrors: Set<String>
    /// Self-test only: the next N attribute reads fail, then reads succeed (a transient AX error).
    var transientReadFailures = 0
    private var _children: [JSONAXNode] = []
    private var _visibleChildren: [JSONAXNode]?
    weak var parent: JSONAXNode?
    weak var rootRef: JSONAXNode?

    var children: [JSONAXNode] { _children }

    init(data: JSONAXNodeData, inheritedPid: pid_t, parent: JSONAXNode? = nil, rootRef: JSONAXNode? = nil) {
        let resolvedPid = data.pid ?? inheritedPid
        self.id = data.id
        self.pid = resolvedPid
        self.role = data.role
        self.subrole = data.subrole
        self.title = data.title
        self.axDescription = data.description
        self.help = data.help
        self.identifier = data.identifier
        self.placeholder = data.placeholder
        self.value = data.value
        self.url = data.url
        self.enabled = data.enabled
        self.selected = data.selected
        self.expanded = data.expanded
        self.focused = data.focused
        self.edited = data.edited ?? false
        self.cmdChar = data.cmdChar
        self.cmdModifiers = data.cmdModifiers
        if let f = data.frame, f.count == 4 {
            self.rect = CGRect(x: f[0], y: f[1], width: f[2], height: f[3])
        } else {
            self.rect = nil
        }
        self.defaultButtonId = data.defaultButtonId
        self.cancelButtonId = data.cancelButtonId
        self.closeButtonId = data.closeButtonId
        self.titleUIElementId = data.titleUIElementId
        self.labelUIElementIds = data.labelUIElementIds ?? []
        self.axError = data.axError ?? false
        self.attrErrors = Set(data.attrErrors ?? [])
        self.parent = parent
        let effectiveRoot = rootRef ?? self
        self.rootRef = effectiveRoot
        self._children = (data.children ?? []).map {
            JSONAXNode(data: $0, inheritedPid: resolvedPid, parent: self, rootRef: effectiveRoot)
        }
        self._visibleChildren = data.visibleChildren?.map {
            JSONAXNode(data: $0, inheritedPid: resolvedPid, parent: self, rootRef: effectiveRoot)
        }
    }

    func findNode(byId targetId: String) -> JSONAXNode? {
        if id == targetId { return self }
        for child in _children {
            if let found = child.findNode(byId: targetId) {
                return found
            }
        }
        if let vis = _visibleChildren {
            for child in vis {
                if let found = child.findNode(byId: targetId) {
                    return found
                }
            }
        }
        return nil
    }

    func belongsToPid(_ expectedPid: pid_t) -> Bool {
        pid == expectedPid
    }

    func readBatchedAttrs() -> BatchedNodeAttrs {
        if axError || transientReadFailures > 0 {
            transientReadFailures = max(0, transientReadFailures - 1)
            return BatchedNodeAttrs(
                role: .error, subrole: .error, title: .error, description: .error,
                help: .error, identifier: .error, placeholder: .error,
                enabled: .error, selected: .error, expanded: .error, focused: .error,
                frame: nil, url: .error, cmdChar: .error, cmdModifiers: .error,
                hasReadError: true
            )
        }
        func optStr(_ key: String, _ v: String?) -> AXAttrResult<String> {
            if attrErrors.contains(key) { return .error }
            return v.map { AXAttrResult(value: $0, status: .ok) } ?? .absent
        }
        func optBool(_ key: String, _ v: Bool?) -> AXAttrResult<Bool> {
            if attrErrors.contains(key) { return .error }
            return v.map { AXAttrResult(value: $0, status: .ok) } ?? .absent
        }
        func optInt(_ key: String, _ v: Int?) -> AXAttrResult<Int> {
            if attrErrors.contains(key) { return .error }
            return v.map { AXAttrResult(value: $0, status: .ok) } ?? .absent
        }
        let roleRes = attrErrors.contains("role") ? AXAttrResult<String>.error : AXAttrResult(value: role, status: .ok)
        let subroleRes = optStr("subrole", subrole)
        let titleRes = optStr("title", title)
        let descRes = optStr("description", axDescription)
        let helpRes = optStr("help", help)
        let identRes = optStr("identifier", identifier)
        let phRes = optStr("placeholder", placeholder)
        let enRes = optBool("enabled", enabled)
        let selRes = optBool("selected", selected)
        let expRes = optBool("expanded", expanded)
        let focRes = optBool("focused", focused)
        let urlRes = optStr("url", url)
        let cmdRes = optStr("cmd_char", cmdChar)
        let modRes = optInt("cmd_modifiers", cmdModifiers)
        let anyErr = BatchedNodeAttrs.computeHasReadError(
            role: roleRes,
            subrole: subroleRes,
            title: titleRes,
            description: descRes,
            help: helpRes,
            identifier: identRes,
            placeholder: phRes,
            selected: selRes,
            url: urlRes,
            cmdChar: cmdRes,
            cmdModifiers: modRes
        )
        return BatchedNodeAttrs(
            role: roleRes,
            subrole: subroleRes,
            title: titleRes,
            description: descRes,
            help: helpRes,
            identifier: identRes,
            placeholder: phRes,
            enabled: enRes,
            selected: selRes,
            expanded: expRes,
            focused: focRes,
            frame: rect,
            url: urlRes,
            cmdChar: cmdRes,
            cmdModifiers: modRes,
            hasReadError: anyErr
        )
    }

    func stringAttributeWithStatus(_ attr: String) -> (String?, AXAttrStatus) {
        if axError { return (nil, .error) }
        let raw: String?
        switch attr {
        case kAXRoleAttribute: raw = role
        case kAXSubroleAttribute: raw = subrole
        case kAXTitleAttribute: raw = title
        case kAXDescriptionAttribute: raw = axDescription
        case kAXHelpAttribute: raw = help
        case kAXIdentifierAttribute: raw = identifier
        case kAXPlaceholderValueAttribute: raw = placeholder
        case kAXURLAttribute: raw = url
        case kAXMenuItemCmdCharAttribute: raw = cmdChar
        default: raw = nil
        }
        if let raw { return (raw, .ok) }
        return (nil, .absent)
    }

    func rawValueWithStatus(role: String, maxBytes: Int) -> (value: String?, status: AXAttrStatus, truncated: Bool) {
        if axError || attrErrors.contains("value") { return (nil, .error, false) }
        guard let v = value else { return (nil, .absent, false) }
        if maxBytes > 0 && v.utf8.count > maxBytes {
            return (String(v.utf8.prefix(maxBytes)) ?? String(v.prefix(maxBytes)), .ok, true)
        }
        return (v, .ok, false)
    }

    func displayValueWithStatus(role: String, maxLen: Int) -> (String?, AXAttrStatus) {
        let (val, st, _) = rawValueWithStatus(role: role, maxBytes: 4 * 1024 * 1024)
        guard let val else { return (nil, st) }
        if val.utf8.count <= maxLen {
            return (val, st)
        }
        return (String(val.prefix(maxLen)), st)
    }

    func secureFieldIsFilled() -> Bool? {
        if axError { return nil }
        return !(value ?? "").isEmpty
    }

    func frame() -> CGRect? {
        rect
    }

    func childrenWithStatus() -> ([any AXNode], AXAttrStatus) {
        if axError || attrErrors.contains("children") { return ([], .error) }
        return (_children, .ok)
    }

    func visibleOrAllChildrenWithStatus() -> ([any AXNode], AXAttrStatus) {
        if axError || attrErrors.contains("children") { return ([], .error) }
        if let vis = _visibleChildren, !vis.isEmpty {
            return (vis, .ok)
        }
        return (_children, .ok)
    }

    func parentNode() -> (any AXNode)? {
        if attrErrors.contains("parent") { return nil }
        return parent
    }

    private static func isSecureJSONNode(_ node: JSONAXNode) -> Bool {
        let lowRole = HandsPolicy.asciiLower(node.role)
        let lowSub = HandsPolicy.asciiLower(node.subrole ?? "")
        return AXEngine.secureRoleTokens.contains(lowRole) || AXEngine.secureRoleTokens.contains(lowSub)
    }

    func linkedLabelTextWithStatus(expectedPid: pid_t) -> (String?, AXAttrStatus) {
        if axError || attrErrors.contains("linked_label") {
            return (nil, .error)
        }
        let searchRoot = rootRef ?? self
        var sawError = false
        if let tid = titleUIElementId,
           let node = searchRoot.findNode(byId: tid)
        {
            if !node.belongsToPid(expectedPid) || node.axError {
                sawError = true
            } else if !Self.isSecureJSONNode(node) {
                let text = node.title ?? node.value ?? node.axDescription
                if let text, !text.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty {
                    return (AXEngine.cleanAndRedactText(text, maxLen: 200), .ok)
                }
            }
        }
        if !labelUIElementIds.isEmpty {
            var parts: [String] = []
            for lid in labelUIElementIds.prefix(4) {
                if let node = searchRoot.findNode(byId: lid) {
                    if !node.belongsToPid(expectedPid) || node.axError {
                        sawError = true
                        continue
                    }
                    if Self.isSecureJSONNode(node) { continue }
                    if let text = node.title ?? node.value ?? node.axDescription,
                       !text.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty
                    {
                        parts.append(AXEngine.cleanAndRedactText(text, maxLen: 200))
                    }
                }
            }
            if !parts.isEmpty {
                return (parts.joined(separator: " "), sawError ? .error : .ok)
            }
        }
        return (nil, sawError ? .error : .absent)
    }

    func defaultButton() -> (any AXNode)? {
        guard let targetId = defaultButtonId else { return nil }
        return findNode(byId: targetId)
    }

    func cancelButton() -> (any AXNode)? {
        guard let targetId = cancelButtonId else { return nil }
        return findNode(byId: targetId)
    }

    func closeButton() -> (any AXNode)? {
        guard let targetId = closeButtonId else { return nil }
        return findNode(byId: targetId)
    }

    func isEditedWithStatus() -> (Bool, AXAttrStatus) {
        if axError || attrErrors.contains("edited") {
            return (true, .error)
        }
        return (edited, .ok)
    }

    func isEqualNode(_ other: any AXNode) -> Bool {
        guard let rhs = other as? JSONAXNode else { return false }
        return self === rhs
    }

    func hashNode(into hasher: inout Hasher) {
        hasher.combine(ObjectIdentifier(self))
    }
}

struct SnapshotWalkOutput {
    let elementsJson: [[String: Any]]
    let textsJson: [[String: Any]]
    let indexedMap: [UInt32: IndexedElement]
    let treeNode: [String: Any]?
    let truncated: Bool
    let truncatedBy: [String]
    let readMode: String
    let focusedIndex: Int?
}

extension AXEngine {
    // MARK: - Low-Level AX Readers

    func setAXTimeout(_ element: AXUIElement) {
        AXUIElementSetMessagingTimeout(element, axTimeoutSeconds)
    }

    /// Guards against out-of-process XPC (`NSRemoteView` / `AXRemoteUIElement`) crossings.
    func elementBelongsToPid(_ el: AXUIElement, _ expectedPid: pid_t) -> Bool {
        var pid: pid_t = 0
        return AXUIElementGetPid(el, &pid) == .success && pid == expectedPid
    }

    func hasPopulatedElectronTree(_ appElement: AXUIElement, expectedPid: pid_t) -> Bool {
        let windows = axWindows(of: appElement, expectedPid: expectedPid)
        for win in windows {
            setAXTimeout(win)
            if let children = axAttribute(win, kAXChildrenAttribute) as? [AXUIElement], !children.isEmpty {
                for child in children.prefix(32) where elementBelongsToPid(child, expectedPid) {
                    setAXTimeout(child)
                    let role = axString(child, kAXRoleAttribute) ?? ""
                    if role == "AXWebArea" {
                        return true
                    }
                    if let grand = axAttribute(child, kAXChildrenAttribute) as? [AXUIElement], !grand.isEmpty {
                        return true
                    }
                }
            }
        }
        return false
    }

    func axAttributeWithStatus(_ element: AXUIElement, _ attr: String) -> (CFTypeRef?, AXError) {
        var value: CFTypeRef?
        let err = AXUIElementCopyAttributeValue(element, attr as CFString, &value)
        return (err == .success ? value : nil, err)
    }

    func axAttribute(_ element: AXUIElement, _ attr: String) -> CFTypeRef? {
        axAttributeWithStatus(element, attr).0
    }

    func axString(_ element: AXUIElement, _ attr: String) -> String? {
        axAttribute(element, attr) as? String
    }

    /// Returns `nil` when the boolean attribute cannot be read so security checks can fail closed.
    func axBool(_ element: AXUIElement, _ attr: String) -> Bool? {
        guard let raw = axAttribute(element, attr) else { return nil }
        if let b = raw as? Bool { return b }
        if let n = raw as? NSNumber { return n.boolValue }
        return nil
    }

    func axFrame(_ element: AXUIElement) -> CGRect? {
        RealAXNode(element: element, timeoutSeconds: axTimeoutSeconds).frame()
    }

    static func frameHash(for rect: CGRect?) -> String {
        guard let rect else { return "none" }
        let spec = "\(Int(rect.origin.x.rounded())),\(Int(rect.origin.y.rounded())),\(Int(rect.size.width.rounded())),\(Int(rect.size.height.rounded()))"
        let digest = SHA256.hash(data: Data(spec.utf8))
        return digest.prefix(8).map { String(format: "%02x", $0) }.joined()
    }

    static func isSecureAttrs(_ attrs: BatchedNodeAttrs) -> Bool {
        if attrs.role.status == .error || attrs.subrole.status == .error {
            return true
        }
        let role = HandsPolicy.asciiLower(attrs.role.value ?? "")
        if secureRoleTokens.contains(role) { return true }
        let subrole = HandsPolicy.asciiLower(attrs.subrole.value ?? "")
        if secureRoleTokens.contains(subrole) { return true }
        return false
    }

    func isSingleSecureNode(_ node: any AXNode) -> Bool {
        Self.isSecureAttrs(node.readBatchedAttrs())
    }

    func isSingleSecureElement(_ element: AXUIElement) -> Bool {
        isSingleSecureNode(RealAXNode(element: element, timeoutSeconds: axTimeoutSeconds))
    }

    func containsSecureChildNode(_ node: any AXNode, expectedPid: pid_t? = nil, remainingDepth: Int) -> Bool {
        guard remainingDepth > 0 else { return false }
        if let pid = expectedPid, !node.belongsToPid(pid) {
            return true
        }
        let (children, status) = node.childrenWithStatus()
        if status == .error {
            return true
        }
        if children.count > 256 {
            return true
        }
        for child in children {
            if let pid = expectedPid, !child.belongsToPid(pid) {
                return true
            }
            if isSingleSecureNode(child) {
                return true
            }
            if remainingDepth > 1 && containsSecureChildNode(child, expectedPid: expectedPid, remainingDepth: remainingDepth - 1) {
                return true
            }
        }
        return false
    }

    func containsSecureChild(_ element: AXUIElement, expectedPid: pid_t? = nil, remainingDepth: Int) -> Bool {
        containsSecureChildNode(
            RealAXNode(element: element, timeoutSeconds: axTimeoutSeconds),
            expectedPid: expectedPid,
            remainingDepth: remainingDepth
        )
    }

    /// Returns `true` if `element` itself, any ancestor up to `maxTreeDepth + 4` levels, or
    /// (for container roles) any descendant is an `AXSecureTextField` / password input,
    /// OR on any cross-PID crossing or AX read error (fail-closed).
    func isSecureElementOrDescendant(_ element: AXUIElement, expectedPid: pid_t) -> Bool {
        var current: AXUIElement? = element
        for _ in 0..<(maxTreeDepth + 4) {
            guard let el = current else { break }
            guard elementBelongsToPid(el, expectedPid) else {
                return true
            }
            setAXTimeout(el)
            if isSingleSecureElement(el) {
                return true
            }
            let (parentRaw, parentErr) = axAttributeWithStatus(el, kAXParentAttribute)
            if parentErr == .noValue || parentErr == .attributeUnsupported {
                break
            }
            if parentErr != .success {
                return true
            }
            guard let parent = parentRaw, CFGetTypeID(parent) == AXUIElementGetTypeID() else {
                break
            }
            current = (parent as! AXUIElement)
        }
        let (roleRaw, roleErr) = axAttributeWithStatus(element, kAXRoleAttribute)
        if roleErr != .success && roleErr != .noValue && roleErr != .attributeUnsupported {
            return true
        }
        let role = (roleRaw as? String) ?? ""
        if Self.secureContainerRoles.contains(role)
            && containsSecureChild(element, expectedPid: expectedPid, remainingDepth: 2)
        {
            return true
        }
        return false
    }

    func defaultButton(of container: AXUIElement) -> AXUIElement? {
        guard let raw = axAttribute(container, kAXDefaultButtonAttribute),
              CFGetTypeID(raw) == AXUIElementGetTypeID() else {
            return nil
        }
        return (raw as! AXUIElement)
    }

    func enclosingSheet(
        of element: AXUIElement,
        window: AXUIElement,
        expectedPid: pid_t
    ) -> AXUIElement? {
        var current: AXUIElement? = element
        for _ in 0..<(maxTreeDepth + 4) {
            guard let el = current, elementBelongsToPid(el, expectedPid) else { break }
            setAXTimeout(el)
            let role = axString(el, kAXRoleAttribute) ?? ""
            if role == "AXSheet" {
                return el
            }
            if CFEqual(el, window) {
                break
            }
            guard let parent = axAttribute(el, kAXParentAttribute),
                  CFGetTypeID(parent) == AXUIElementGetTypeID() else {
                break
            }
            current = (parent as! AXUIElement)
        }
        return nil
    }

    func collectDefaultButtons(
        for element: AXUIElement,
        window: AXUIElement,
        expectedPid: pid_t
    ) -> (sheet: AXUIElement?, buttons: [AXUIElement]) {
        var buttons: [AXUIElement] = []
        if let winBtn = defaultButton(of: window), elementBelongsToPid(winBtn, expectedPid) {
            buttons.append(winBtn)
        }
        let sheet = enclosingSheet(of: element, window: window, expectedPid: expectedPid)
        if let s = sheet, let sheetBtn = defaultButton(of: s), elementBelongsToPid(sheetBtn, expectedPid) {
            buttons.append(sheetBtn)
        }
        return (sheet, buttons)
    }

    func focusedOrMainWindow(
        of appElement: AXUIElement,
        expectedPid: pid_t,
        fallbackWindows: [AXUIElement]
    ) -> AXUIElement? {
        for attr in [kAXFocusedWindowAttribute, kAXMainWindowAttribute] {
            if let raw = axAttribute(appElement, attr),
               CFGetTypeID(raw) == AXUIElementGetTypeID() {
                let win = raw as! AXUIElement
                if elementBelongsToPid(win, expectedPid) {
                    setAXTimeout(win)
                    return win
                }
            }
        }
        if let first = fallbackWindows.first {
            setAXTimeout(first)
            return first
        }
        return nil
    }

    /// Fail-closed minimized check: returns `true` when minimized OR when `AXMinimized` cannot be read.
    func isWindowMinimizedFailClosed(_ window: AXUIElement) -> Bool {
        axBool(window, kAXMinimizedAttribute) != false
    }

    func axWindows(of appElement: AXUIElement, expectedPid: pid_t) -> [AXUIElement] {
        guard let raw = axAttribute(appElement, kAXWindowsAttribute) as? [AXUIElement] else {
            return []
        }
        return raw.filter { elementBelongsToPid($0, expectedPid) }
    }

    static func matchWindowIndex(
        count: Int,
        query: String,
        allowTitleMatch: Bool,
        titleAt: (Int) -> String
    ) -> Int? {
        if count <= 0 { return nil }
        let trimmed = query.trimmingCharacters(in: .whitespacesAndNewlines)
        if trimmed.isEmpty { return 0 }
        if let idx = Int(trimmed), idx >= 0, idx < count {
            return idx
        }
        guard allowTitleMatch else { return nil }
        for idx in 0..<count {
            let title = titleAt(idx)
            if title == trimmed || title.localizedCaseInsensitiveContains(trimmed) {
                return idx
            }
        }
        return nil
    }

    func findWindow(
        appElement: AXUIElement,
        expectedPid: pid_t,
        query: String,
        allowTitleMatch: Bool = true
    ) -> (AXUIElement, String, Int)? {
        let windows = axWindows(of: appElement, expectedPid: expectedPid)
        var cachedTitles: [Int: String] = [:]
        guard let idx = Self.matchWindowIndex(
            count: windows.count,
            query: query,
            allowTitleMatch: allowTitleMatch,
            titleAt: { i in
                setAXTimeout(windows[i])
                let title = axString(windows[i], kAXTitleAttribute) ?? ""
                cachedTitles[i] = title
                return title
            }
        ) else {
            return nil
        }
        let w = windows[idx]
        setAXTimeout(w)
        let title = cachedTitles[idx] ?? (axString(w, kAXTitleAttribute) ?? "")
        return (w, title, idx)
    }

    /// The window title a reply carries. A title is window text (a mail's subject, a file's name), so without
    /// `read_text` the window has only its number.
    static func shownWindowTitle(_ title: String, index: Int, readText: Bool) -> String {
        readText ? cleanAndRedactText(title, maxLen: 200) : "Window \(index)"
    }

    /// The window a snapshot without `read_text` may name: the front one, or one by its number (`2`, `Window 2`). Nil for
    /// a title: whether one matches would tell the caller, part by part, the title the reply does not show.
    static func labelsOnlyWindowQuery(_ query: String) -> String? {
        var number = query.trimmingCharacters(in: .whitespacesAndNewlines)
        if number.lowercased().hasPrefix("window ") { number = String(number.dropFirst(7)) }
        return number.utf8.allSatisfy { (48...57).contains($0) } ? number : nil
    }

    func findVerticalScrollBar(
        in element: AXUIElement,
        expectedPid: pid_t,
        depth: Int
    ) -> AXUIElement? {
        if depth > maxTreeDepth { return nil }
        guard elementBelongsToPid(element, expectedPid) else { return nil }
        setAXTimeout(element)
        let role = axString(element, kAXRoleAttribute) ?? ""
        if role == "AXScrollBar" {
            let orientation = axString(element, kAXOrientationAttribute) ?? ""
            if orientation.isEmpty || orientation == kAXVerticalOrientationValue {
                return element
            }
        }
        if let children = axAttribute(element, kAXChildrenAttribute) as? [AXUIElement] {
            for child in children.prefix(64) {
                if let bar = findVerticalScrollBar(in: child, expectedPid: expectedPid, depth: depth + 1) {
                    return bar
                }
            }
        }
        return nil
    }

    // MARK: - Read Verbs & Readable Snapshot v2

    func runApps(args: [String: Any]) throws -> [String: Any] {
        let rawList = args["allowlist"] as? [[String: Any]] ?? []
        var specs: [AllowlistSpec] = []
        for row in rawList {
            guard let b = row["bundle_id"] as? String,
                  let t = row["team_id"] as? String else { continue }
            specs.append(AllowlistSpec(
                bundleId: b,
                teamId: t,
                electron: row["electron"] as? Bool ?? false,
                allowBrowser: row["allow_browser"] as? Bool ?? false
            ))
        }

        var verifiedApps: [[String: Any]] = []
        for running in NSWorkspace.shared.runningApplications {
            guard !running.isTerminated, running.activationPolicy == .regular else { continue }
            guard let bid = running.bundleIdentifier, !bid.isEmpty else { continue }
            guard let spec = specs.first(where: { HandsPolicy.asciiEqualIgnoreCase($0.bundleId, bid) }) else {
                continue
            }
            if let verified = try? HandsPolicy.verifyLiveProcess(
                pid: running.processIdentifier,
                expectedBundleId: spec.bundleId,
                expectedTeamId: spec.teamId,
                electronHint: spec.electron,
                allowBrowser: spec.allowBrowser
            ) {
                verifiedApps.append([
                    "bundle_id": verified.bundleId,
                    "team_id": verified.teamId,
                    "is_apple_platform": verified.isApplePlatform,
                    "name": verified.localizedName,
                    "executable": verified.executableName,
                    "pid": Int(verified.pid),
                    "electron": verified.isElectron,
                    "frontmost": running.isActive,
                ])
            }
        }
        return ["apps": verifiedApps]
    }

    func runWindows(spec: AllowlistSpec, readText: Bool) throws -> [String: Any] {
        if let handoff = preflightActiveDisplay() { return handoff }
        try requireAccessibilityTrust()
        let proc = try HandsPolicy.findAndVerifyApp(
            bundleId: spec.bundleId,
            expectedTeamId: spec.teamId,
            electronHint: spec.electron,
            allowBrowser: spec.allowBrowser
        )
        let appEl = AXUIElementCreateApplication(proc.pid)
        setAXTimeout(appEl)
        let procKey = ProcessKey(pid: proc.pid, startStamp: proc.startStamp)
        if let yield = ensureElectronManualAX(proc: proc, appElement: appEl, waitForTree: true) {
            return yield
        }
        defer { releaseManualAXIfUnused(for: procKey) }

        let windows = axWindows(of: appEl, expectedPid: proc.pid)
        var out: [[String: Any]] = []
        for (idx, w) in windows.enumerated() {
            setAXTimeout(w)
            var row: [String: Any] = [
                "index": idx,
                "title": Self.shownWindowTitle(
                    axString(w, kAXTitleAttribute) ?? "", index: idx, readText: readText),
                "minimized": isWindowMinimizedFailClosed(w),
                "main": axBool(w, kAXMainAttribute) ?? false,
            ]
            if let frame = axFrame(w) {
                row["frame"] = [
                    "x": Int(frame.origin.x.rounded()),
                    "y": Int(frame.origin.y.rounded()),
                    "w": Int(frame.size.width.rounded()),
                    "h": Int(frame.size.height.rounded()),
                ]
            }
            out.append(row)
        }
        return [
            "bundle_id": proc.bundleId,
            "windows": out,
        ]
    }

    private static func isUnlabeledWrapper(_ attrs: BatchedNodeAttrs, childCount: Int) -> Bool {
        guard childCount == 1 else { return false }
        let role = attrs.role.value ?? ""
        guard role == "AXGroup" || role == "AXUnknown" else { return false }
        let hasLabel = !(attrs.title.value ?? "").isEmpty
            || !(attrs.description.value ?? "").isEmpty
            || !(attrs.identifier.value ?? "").isEmpty
        return !hasLabel
    }

    private static func approxDictBytes(_ dict: [String: Any]) -> Int {
        if let data = try? JSONSerialization.data(withJSONObject: dict, options: []) {
            return data.count + 2
        }
        return 128
    }

    /// Walks an `AXNode` tree (live `RealAXNode` or offline `JSONAXNode`) using batched attribute
    /// reads, semantic wrapper depth collapse, secure-field stubs (zero value/length), Luhn redaction,
    /// `read_text` gating, and explicit `truncated_by` accounting.
    func walkSnapshotNodes(
        root: any AXNode,
        expectedPid: pid_t,
        bundleId: String,
        teamId: String,
        windowTitle: String,
        windowIndex: Int = 0,
        includeTree: Bool,
        readText: Bool = false,
        maxReplyBytesOverride: Int? = nil
    ) -> SnapshotWalkOutput {
        let replyCap = maxReplyBytesOverride ?? maxSnapshotReplyBytes
        let deadline = Date().addingTimeInterval(maxSnapshotSeconds)
        var visited = 0
        var nextIdx: UInt32 = 0
        var indexedMap: [UInt32: IndexedElement] = [:]
        var elementsJson: [[String: Any]] = []
        var textsJson: [[String: Any]] = []
        var truncatedReasons: Set<String> = []
        let cleanWindowTitle = Self.cleanAndRedactText(windowTitle, maxLen: 200)
        let shownWindowTitle = Self.shownWindowTitle(windowTitle, index: windowIndex, readText: readText)
        var focusedIndex: Int?
        var estimatedBytes = 512
        var replySizeExceeded = false

        var initialDefaultButtons: [any AXNode] = []
        if let winBtn = root.defaultButton(), winBtn.belongsToPid(expectedPid) {
            initialDefaultButtons.append(winBtn)
        }

        func walk(
            _ node: any AXNode,
            rawDepth: Int,
            semanticDepth: Int,
            activeDefaults: [any AXNode],
            precedingStaticText: String?
        ) -> (tree: [String: Any]?, staticText: String?) {
            if replySizeExceeded || estimatedBytes >= replyCap {
                replySizeExceeded = true
                truncatedReasons.insert("reply_size")
                return (nil, nil)
            }
            if Date() >= deadline {
                truncatedReasons.insert("time")
                return (nil, nil)
            }
            if rawDepth > maxTreeDepth || semanticDepth > maxSemanticTreeDepth {
                truncatedReasons.insert("depth")
                return (nil, nil)
            }
            if visited >= maxVisitedNodes {
                truncatedReasons.insert("nodes")
                return (nil, nil)
            }
            // Refuse out-of-process XPC (`NSRemoteView` / `AXRemoteUIElement`) nodes.
            guard node.belongsToPid(expectedPid) else {
                truncatedReasons.insert("other_process")
                return (nil, nil)
            }
            visited += 1

            let attrs = node.readBatchedAttrs()
            if attrs.hasReadError {
                truncatedReasons.insert("ax_error")
                // Never index or read kAXValueAttribute when role or subrole could not be read
                // (e.g. a web password field whose AXSecureTextField subrole failed).
                if attrs.role.status == .error || attrs.subrole.status == .error {
                    return (nil, nil)
                }
            }
            let role = attrs.role.value ?? ""
            let subrole = attrs.subrole.value ?? ""

            // Secure field stub: index + label + optional filled: bool ONLY (ZERO value, ZERO length, never descend).
            if Self.isSecureAttrs(attrs) {
                guard nextIdx < UInt32(maxIndexedElements) else {
                    truncatedReasons.insert("nodes")
                    return (nil, nil)
                }
                let (linkedOpt, linkedSt) = node.linkedLabelTextWithStatus(expectedPid: expectedPid)
                if linkedSt == .error { truncatedReasons.insert("ax_error") }
                let linked = linkedOpt ?? ""
                let rawTitle = attrs.title.value ?? ""
                let desc = attrs.description.value ?? ""
                let help = attrs.help.value ?? ""
                let ident = attrs.identifier.value ?? ""
                let labelFrom = !linked.isEmpty ? linked : (readText ? (precedingStaticText ?? "") : "")
                let resolvedLabel = !rawTitle.isEmpty ? rawTitle
                    : (!desc.isEmpty ? desc
                        : (!linked.isEmpty ? linked
                            : (!help.isEmpty ? help : (!labelFrom.isEmpty ? labelFrom : ident))))
                let cleanLabel = Self.cleanAndRedactText(resolvedLabel, maxLen: 200)
                let filled = node.secureFieldIsFilled()
                let idx = nextIdx
                var stub: [String: Any] = [
                    "index": Int(idx),
                    "role": role.isEmpty ? "AXSecureTextField" : role,
                    "subrole": subrole,
                    "label": cleanLabel,
                    "secure": true,
                ]
                if let filled {
                    stub["filled"] = filled
                }
                let treeStub: [String: Any]? = includeTree ? ["role": role, "index": Int(idx), "secure": true] : nil
                let treeCost = treeStub.map { Self.approxDictBytes($0) } ?? 0
                let cost = Self.approxDictBytes(stub) + treeCost
                if estimatedBytes + cost > replyCap {
                    replySizeExceeded = true
                    truncatedReasons.insert("reply_size")
                    return (nil, nil)
                }
                nextIdx += 1
                estimatedBytes += cost
                if let real = node as? RealAXNode {
                    indexedMap[idx] = IndexedElement(
                        index: idx,
                        witness: secureWitness(
                            node: node, attrs: attrs, linkedLabel: linked, expectedPid: expectedPid),
                        element: real.element,
                        isSecure: true
                    )
                }
                if attrs.focused.value == true {
                    focusedIndex = Int(idx)
                }
                elementsJson.append(stub)
                return (treeStub, nil)
            }

            var nextDefaults = activeDefaults
            if role == "AXSheet",
               let sheetBtn = node.defaultButton(),
               sheetBtn.belongsToPid(expectedPid)
            {
                nextDefaults.append(sheetBtn)
            }

            let (linkedOpt, linkedSt) = node.linkedLabelTextWithStatus(expectedPid: expectedPid)
            if linkedSt == .error { truncatedReasons.insert("ax_error") }
            let linked = linkedOpt ?? ""
            let isInputRole = Self.valueFieldRoles.contains(role)
            // In labels_only (readText == false), NEVER leak preceding static chat prose onto controls;
            // only emit explicit AXTitleUIElement/AXLabelUIElements linked labels.
            let labelFrom: String
            if !linked.isEmpty {
                labelFrom = linked
            } else if readText && isInputRole {
                labelFrom = precedingStaticText ?? ""
            } else {
                labelFrom = ""
            }
            let witness = computeWitnessFromBatched(
                node: node,
                attrs: attrs,
                linkedLabel: linked,
                defaultButtons: nextDefaults,
                expectedPid: expectedPid
            )

            // Reserve tree node bytes BEFORE emitting element/children so `tree: true` never exceeds replyCap.
            let treeBaseCost: Int
            if includeTree {
                let shell: [String: Any] = [
                    "role": witness.role,
                    "title": witness.title,
                    "index": 0,
                    "children": [],
                ]
                treeBaseCost = Self.approxDictBytes(shell)
                if estimatedBytes + treeBaseCost > replyCap {
                    replySizeExceeded = true
                    truncatedReasons.insert("reply_size")
                    return (nil, nil)
                }
                estimatedBytes += treeBaseCost
            } else {
                treeBaseCost = 0
            }
            _ = treeBaseCost

            // Emit readable static text ONLY when `readText == true` (redact BEFORE truncating).
            var ownStaticText: String?
            if readText && Self.staticTextRoles.contains(role) {
                let valRaw: String?
                if !attrs.hasReadError {
                    let (v, valSt) = node.displayValueWithStatus(role: role, maxLen: 65536)
                    if valSt == .error {
                        truncatedReasons.insert("ax_error")
                    }
                    valRaw = v
                } else {
                    valRaw = nil
                }
                let rawText = (valRaw?.isEmpty == false) ? valRaw! : (attrs.title.value ?? "")
                let cleaned = Self.cleanAndRedactText(rawText, maxLen: 2000)
                if !cleaned.isEmpty {
                    ownStaticText = String(cleaned.prefix(200))
                    let row: [String: Any] = ["role": role, "text": cleaned]
                    let cost = Self.approxDictBytes(row)
                    if estimatedBytes + cost > replyCap {
                        replySizeExceeded = true
                        truncatedReasons.insert("reply_size")
                        return (nil, nil)
                    }
                    estimatedBytes += cost
                    textsJson.append(row)
                }
            }

            var assignedIndex: UInt32?
            if Self.interactiveRoles.contains(witness.role),
               !(Self.secureContainerRoles.contains(witness.role)
                   && containsSecureChildNode(node, expectedPid: expectedPid, remainingDepth: 2))
            {
                if nextIdx >= UInt32(maxIndexedElements) {
                    truncatedReasons.insert("nodes")
                } else {
                    let idx = nextIdx
                    let wh = witness.witnessHash(
                        bundleId: bundleId,
                        teamId: teamId,
                        windowTitle: cleanWindowTitle
                    )
                    var elDict: [String: Any] = [
                        "index": Int(idx),
                        "role": witness.role,
                        "subrole": witness.subrole,
                        "title": witness.title,
                        "label": witness.label,
                        "description": witness.description,
                        "identifier": witness.identifier,
                        "frame_hash": witness.frameHash,
                        "is_default_button": witness.isDefaultButton,
                        "window_title": shownWindowTitle,
                        "witness_hash": wh,
                    ]
                    if !labelFrom.isEmpty {
                        elDict["label_from"] = Self.cleanAndRedactText(labelFrom, maxLen: 200)
                    }
                    if let ph = attrs.placeholder.value, !ph.isEmpty {
                        elDict["placeholder"] = Self.cleanAndRedactText(ph, maxLen: 200)
                    }
                    var stateDict: [String: Bool] = [:]
                    if attrs.enabled.value == true { stateDict["enabled"] = true }
                    if attrs.selected.value == true { stateDict["selected"] = true }
                    if attrs.expanded.value == true { stateDict["expanded"] = true }
                    if attrs.focused.value == true {
                        stateDict["focused"] = true
                        focusedIndex = Int(idx)
                    }
                    if !stateDict.isEmpty {
                        elDict["state"] = stateDict
                    }
                    if readText && !attrs.hasReadError && Self.valueFieldRoles.contains(witness.role) {
                        let (valRaw, valSt) = node.displayValueWithStatus(role: witness.role, maxLen: 65536)
                        if valSt == .error {
                            truncatedReasons.insert("ax_error")
                        }
                        if let v = valRaw, !v.isEmpty {
                            let redacted = Self.cleanAndRedactText(v, maxLen: 500)
                            elDict["value"] = redacted
                        }
                    }
                    let cost = Self.approxDictBytes(elDict)
                    if estimatedBytes + cost > replyCap {
                        replySizeExceeded = true
                        truncatedReasons.insert("reply_size")
                        return (nil, nil)
                    } else {
                        nextIdx += 1
                        assignedIndex = idx
                        estimatedBytes += cost
                        if let real = node as? RealAXNode {
                            indexedMap[idx] = IndexedElement(
                                index: idx,
                                witness: witness,
                                element: real.element,
                                isSecure: false
                            )
                        }
                        elementsJson.append(elDict)
                    }
                }
            }

            var childNodes: [[String: Any]] = []
            let (children, childStatus) = node.visibleOrAllChildrenWithStatus()
            if childStatus == .error {
                truncatedReasons.insert("ax_error")
            }
            let wrapper = Self.isUnlabeledWrapper(attrs, childCount: children.count)
            let nextSemanticDepth = wrapper ? semanticDepth : semanticDepth + 1
            var lastStaticInGroup: String?
            for child in children {
                if replySizeExceeded || estimatedBytes >= replyCap {
                    replySizeExceeded = true
                    truncatedReasons.insert("reply_size")
                    break
                }
                if Date() >= deadline {
                    truncatedReasons.insert("time")
                    break
                }
                if visited >= maxVisitedNodes {
                    truncatedReasons.insert("nodes")
                    break
                }
                let childRes = walk(
                    child,
                    rawDepth: rawDepth + 1,
                    semanticDepth: nextSemanticDepth,
                    activeDefaults: nextDefaults,
                    precedingStaticText: lastStaticInGroup
                )
                if let st = childRes.staticText {
                    lastStaticInGroup = st
                } else {
                    lastStaticInGroup = nil
                }
                if let treeChild = childRes.tree, includeTree {
                    childNodes.append(treeChild)
                }
                if replySizeExceeded {
                    break
                }
            }
            guard includeTree else { return (nil, ownStaticText) }
            var outNode: [String: Any] = [
                "role": witness.role,
            ]
            // Any other title is the window's text: what a status line says, a row's file or mail, a tab's page.
            if readText || (assignedIndex != nil && Self.isControlRole(witness.role, subrole: witness.subrole)) {
                outNode["title"] = witness.title
            }
            if let idx = assignedIndex {
                outNode["index"] = Int(idx)
            }
            if !childNodes.isEmpty {
                outNode["children"] = childNodes
            }
            return (outNode, ownStaticText)
        }

        let rootRes = walk(root, rawDepth: 0, semanticDepth: 0, activeDefaults: initialDefaultButtons, precedingStaticText: nil)
        let sortedReasons = truncatedReasons.sorted()
        return SnapshotWalkOutput(
            elementsJson: elementsJson,
            textsJson: textsJson,
            indexedMap: indexedMap,
            treeNode: rootRes.tree,
            truncated: !sortedReasons.isEmpty,
            truncatedBy: sortedReasons,
            readMode: readText ? "full" : "labels_only",
            focusedIndex: focusedIndex
        )
    }

    func runSnapshot(
        spec: AllowlistSpec,
        callerKey: String,
        windowQuery: String,
        includeTree: Bool,
        readText: Bool = false,
        batchSource: String? = nil,
        batchIndex: UInt32? = nil
    ) throws -> [String: Any] {
        if let handoff = preflightActiveDisplay() { return handoff }
        try requireAccessibilityTrust()
        let proc = try HandsPolicy.findAndVerifyApp(
            bundleId: spec.bundleId,
            expectedTeamId: spec.teamId,
            electronHint: spec.electron,
            allowBrowser: spec.allowBrowser
        )
        let appEl = AXUIElementCreateApplication(proc.pid)
        setAXTimeout(appEl)
        let procKey = ProcessKey(pid: proc.pid, startStamp: proc.startStamp)
        if let yield = ensureElectronManualAX(proc: proc, appElement: appEl, waitForTree: true) {
            return yield
        }
        var keptSnapshot = false
        defer {
            if !keptSnapshot {
                releaseManualAXIfUnused(for: procKey)
            }
        }

        guard var query = readText ? windowQuery : Self.labelsOnlyWindowQuery(windowQuery) else {
            return [
                "handoff": true,
                "reason": "window_not_found",
                "detail": "this lease is labels only, so name the window by its number from `windows`",
            ]
        }
        var container: AXUIElement?
        if let source = batchSource {
            guard let snap = snapshotCache.lookup(id: source, callerKey: callerKey),
                  snap.pid == proc.pid, snap.startStamp == proc.startStamp,
                  let index = batchIndex, let item = snap.elements[index],
                  let parent = axAttribute(item.element, kAXParentAttribute),
                  CFGetTypeID(parent) == AXUIElementGetTypeID(),
                  let n = axWindows(of: appEl, expectedPid: proc.pid).firstIndex(where: { CFEqual($0, snap.windowElement) }),
                  !batchDialog(snap) else { return ["handoff": true, "reason": "ref_stale"] }
            query = String(n)
            container = unsafeBitCast(parent, to: AXUIElement.self)
        }
        guard let (windowEl, windowTitle, windowIndex) = findWindow(
            appElement: appEl,
            expectedPid: proc.pid,
            query: query,
            allowTitleMatch: readText
        ) else {
            return [
                "handoff": true,
                "reason": "window_not_found",
                "window": Self.cleanAndRedactText(windowQuery, maxLen: 200),
            ]
        }
        let cleanTitle = Self.shownWindowTitle(windowTitle, index: windowIndex, readText: readText)
        guard axString(windowEl, kAXRoleAttribute) != nil else {
            return [
                "handoff": true,
                "reason": "ref_stale",
                "window": cleanTitle,
            ]
        }
        if isWindowMinimizedFailClosed(windowEl) {
            return [
                "handoff": true,
                "reason": "window_minimized",
                "window": cleanTitle,
            ]
        }

        if let source = batchSource {
            guard let snap = snapshotCache.lookup(id: source, callerKey: callerKey),
                  CFEqual(windowEl, snap.windowElement), windowTitle == snap.windowTitle,
                  let container, elementBelongsToPid(container, proc.pid),
                  CFEqual(container, windowEl) || axAttribute(container, kAXWindowAttribute).map({ CFEqual($0, windowEl) }) == true
            else { return ["handoff": true, "reason": "ref_stale"] }
        }
        let rootNode = RealAXNode(element: container ?? windowEl, timeoutSeconds: axTimeoutSeconds)
        let walked = walkSnapshotNodes(
            root: rootNode,
            expectedPid: proc.pid,
            bundleId: proc.bundleId,
            teamId: proc.teamId,
            windowTitle: windowTitle,
            windowIndex: windowIndex,
            includeTree: includeTree,
            readText: readText
        )

        let snapId = UUID().uuidString.lowercased()
        let stored = StoredSnapshot(
            snapshotId: snapId,
            callerKey: callerKey,
            pid: proc.pid,
            startStamp: proc.startStamp,
            bundleId: proc.bundleId,
            teamId: proc.teamId,
            electron: proc.isElectron,
            allowBrowser: spec.allowBrowser,
            windowTitle: windowTitle,
            windowElement: windowEl,
            elements: walked.indexedMap
        )
        storeSnapshot(stored)
        keptSnapshot = true

        var out: [String: Any] = [
            "snapshot_id": snapId,
            "bundle_id": proc.bundleId,
            "app_name": proc.localizedName,
            "window": cleanTitle,
            "window_title": cleanTitle,
            "elements": walked.elementsJson,
            "read": walked.readMode,
            "truncated": walked.truncated,
            "truncated_by": walked.truncatedBy,
        ]
        if let focused = walked.focusedIndex {
            out["focused_index"] = focused
        }
        if readText && !walked.textsJson.isEmpty {
            out["texts"] = walked.textsJson
        }
        if includeTree, let tree = walked.treeNode {
            out["tree"] = tree
        }
        return out
    }
}
