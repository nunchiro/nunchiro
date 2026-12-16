//! Multilingual classification lexicons and closed whole-label navigation tables.
//!
//! Pure `#![no_std]` + `alloc` module: words can only RAISE risk, except for the closed
//! whole-label table of strictly view/navigation labels checked only after all payment and
//! commit rules have passed.
use alloc::{string::String, vec::Vec};

/// Invisible, format, bidi, and combining diacritic codepoints stripped during normalization.
pub(crate) fn is_invisible_or_format(ch: char) -> bool {
    matches!(
        ch,
        '\u{00AD}'
            | '\u{034F}'
            | '\u{061C}'
            | '\u{180E}'
            | '\u{200B}'..='\u{200F}'
            | '\u{2028}'..='\u{202E}'
            | '\u{2060}'..='\u{206F}'
            | '\u{FE00}'..='\u{FE0F}'
            | '\u{FEFF}'
            | '\u{E0000}'..='\u{E007F}'
            | '\u{0300}'..='\u{036F}'
    )
}

fn fold_latin_diacritic(ch: char, out: &mut String) {
    match ch {
        'á' | 'à' | 'â' | 'ä' | 'ã' | 'å' | 'ā' | 'ă' | 'ą' => out.push('a'),
        'é' | 'è' | 'ê' | 'ë' | 'ē' | 'ĕ' | 'ė' | 'ę' | 'ě' => out.push('e'),
        'í' | 'ì' | 'î' | 'ï' | 'ĩ' | 'ī' | 'ĭ' | 'į' | 'ı' => out.push('i'),
        'ó' | 'ò' | 'ô' | 'ö' | 'õ' | 'ø' | 'ō' | 'ŏ' | 'ő' => out.push('o'),
        'ú' | 'ù' | 'û' | 'ü' | 'ũ' | 'ū' | 'ŭ' | 'ů' | 'ű' | 'ų' => out.push('u'),
        'ç' | 'ć' | 'ĉ' | 'ċ' | 'č' => out.push('c'),
        'ñ' | 'ń' | 'ņ' | 'ň' => out.push('n'),
        'ý' | 'ÿ' | 'ŷ' => out.push('y'),
        'ś' | 'ŝ' | 'ş' | 'š' => out.push('s'),
        'ź' | 'ż' | 'ž' => out.push('z'),
        'ł' | 'ĺ' | 'ļ' | 'ľ' => out.push('l'),
        'ř' | 'ŕ' | 'ŗ' => out.push('r'),
        'ť' | 'ţ' | 'ŧ' => out.push('t'),
        'ď' | 'đ' => out.push('d'),
        'ğ' | 'ĝ' | 'ġ' | 'ģ' => out.push('g'),
        'ß' => out.push_str("ss"),
        'æ' => out.push_str("ae"),
        'œ' => out.push_str("oe"),
        other => out.push(other),
    }
}

/// Normalizes text before classification: strips invisible/format/combining marks, folds
/// fullwidth ASCII and fullwidth currency symbols, lowercases, and folds common Latin diacritics.
pub(crate) fn normalize_text(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for raw in text.chars() {
        if is_invisible_or_format(raw) {
            continue;
        }
        let folded_width = match raw {
            '\u{FF01}'..='\u{FF5E}' => char::from_u32(raw as u32 - 0xFEE0).unwrap_or(raw),
            '\u{3000}' => ' ',
            '￥' => '¥',
            '￦' => '₩',
            '￡' => '£',
            '￠' => '¢',
            other => other,
        };
        for lc in folded_width.to_lowercase() {
            fold_latin_diacritic(lc, &mut out);
        }
    }
    out
}

/// Normalizes a label for exact whole-label table lookup (collapses whitespace, trims punctuation).
pub(crate) fn normalize_whole_label(text: &str) -> String {
    let norm = normalize_text(text);
    let trimmed = norm
        .trim()
        .trim_end_matches(['…', '.', ':', '›', '»', '‹', '«'])
        .trim();
    let mut out = String::with_capacity(trimmed.len());
    let mut last_space = true;
    for ch in trimmed.chars() {
        if ch.is_whitespace() {
            if !last_space {
                out.push(' ');
                last_space = true;
            }
        } else {
            out.push(ch);
            last_space = false;
        }
    }
    if out.ends_with(' ') {
        out.pop();
    }
    out
}

pub(crate) fn ascii_words(text: &str) -> Vec<String> {
    let mut words = Vec::new();
    let mut cur = String::new();
    let chars: Vec<char> = text.chars().collect();
    for (i, &ch) in chars.iter().enumerate() {
        if ch.is_ascii_alphanumeric() {
            cur.push(ch.to_ascii_lowercase());
        } else if matches!(ch, '\'' | '\u{2019}')
            && !cur.is_empty()
            && chars.get(i + 1).is_some_and(char::is_ascii_alphabetic)
        {
            continue;
        } else if !cur.is_empty() {
            words.push(core::mem::take(&mut cur));
        }
    }
    if !cur.is_empty() {
        words.push(cur);
    }
    words
}

pub(crate) fn has_ascii_phrase(words: &[String], phrase: &[&str]) -> bool {
    if phrase.is_empty() || words.len() < phrase.len() {
        return false;
    }
    words
        .windows(phrase.len())
        .any(|win| win.iter().zip(phrase).all(|(a, b)| a == b))
}

/// Checks whether `haystack` contains `needle` not immediately followed by any excluded suffix char.
pub(crate) fn contains_not_followed_by(haystack: &str, needle: &str, excluded: &[char]) -> bool {
    let mut start = 0;
    while let Some(rel) = haystack[start..].find(needle) {
        let idx = start + rel;
        let after = idx + needle.len();
        let next_ch = haystack[after..].chars().next();
        if !next_ch.is_some_and(|c| excluded.contains(&c)) {
            return true;
        }
        start = after;
    }
    false
}

/// Strong Latin whole-token pay verbs/nouns (explicit inflections only; no open stems like `compr*`).
pub(crate) const STRONG_PAY_WORDS: &[&str] = &[
    // English
    "pay",
    "pays",
    "paying",
    "paid",
    "payment",
    "payments",
    "payer",
    "checkout",
    "buy",
    "buys",
    "buying",
    "bought",
    "purchase",
    "purchases",
    "purchased",
    "purchasing",
    "donate",
    "donates",
    "donated",
    "donating",
    "donation",
    "donations",
    "remit",
    "remittance",
    "billing",
    // Spanish / Portuguese (explicit inflected forms; never `compr*` stem)
    "comprar",
    "compre",
    "compro",
    "comprando",
    "compra",
    "compras",
    "pagar",
    "pague",
    "pago",
    "pagos",
    "pagamento",
    "pagamentos",
    "cobranca",
    "assinar",
    "assinatura",
    "suscribirse",
    "suscripcion",
    // French
    "payez",
    "paiement",
    "acheter",
    "achetez",
    "achat",
    "achats",
    "commander",
    "commandez",
    "abonner",
    "abonnement",
    // German
    "bezahlen",
    "bezahle",
    "bezahlt",
    "bezahlung",
    "zahlen",
    "zahlung",
    "zahlungspflichtig",
    "kostenpflichtig",
    "kaufen",
    "kaufe",
    "kauf",
    "bestellen",
    "bestelle",
    "bestellung",
    "abonnieren",
    // Dutch / Italian
    "betalen",
    "betaal",
    "betaling",
    "kopen",
    "pagare",
    "paga",
    "acquistare",
    "acquista",
    "acquisto",
    "ordina",
    "ordinare",
];

pub(crate) const STRONG_PAY_PHRASES: &[&[&str]] = &[
    &["check", "out"],
    &["place", "order"],
    &["complete", "order"],
    &["confirm", "order"],
    &["order", "now"],
    &["book", "now"],
    &["confirm", "booking"],
    &["complete", "booking"],
    &["buy", "now"],
    &["pay", "now"],
    &["apple", "pay"],
    &["google", "pay"],
    &["samsung", "pay"],
    &["shop", "pay"],
    &["credit", "card"],
    &["debit", "card"],
    &["wire", "transfer"],
    &["bank", "transfer"],
    &["transfer", "funds"],
    &["send", "money"],
    &["jetzt", "kaufen"],
    &["passer", "commande"],
    &["valider", "commande"],
    &["realizar", "pedido"],
    &["finalizar", "compra"],
    &["confirmar", "compra"],
    &["confirmar", "pedido"],
];

/// German compound substrings where words join without spaces.
pub(crate) const GERMAN_COMPOUND_PAY: &[&str] = &[
    "bezahl",
    "zahlungspflicht",
    "kostenpflicht",
    "sofortkauf",
    "kaufen",
    "bestellen",
];

/// Unambiguous CJK strong payment substrings (bare `구독`/`주문`/`예약` handled carefully).
pub(crate) const CJK_STRONG_PAY: &[&str] = &[
    // Korean
    "결제",
    "구매",
    "송금",
    "이체",
    "주문하기",
    "주문 완료",
    "주문완료",
    "주문 확정",
    "주문확정",
    "구독하기",
    "구독 시작",
    "구독시작",
    "유료 구독",
    "유료구독",
    "정기 결제",
    "정기결제",
    "후원",
    "충전",
    "청구하기",
    "바로 구매",
    "바로구매",
    // Japanese
    "支払",
    "購入",
    "決済",
    "送金",
    "振込",
    "課金",
    "チェックアウト",
    "注文を確定",
    "注文確定",
    "注文する",
    "購読する",
    "定期購入",
    // Chinese (Simplified & Traditional)
    "付款",
    "支付",
    "购买",
    "購買",
    "结账",
    "結帳",
    "下单",
    "下單",
    "转账",
    "轉帳",
    "立即购买",
    "立即購買",
    "确认下单",
    "確認下單",
];

/// Weak Latin payment words that require container evidence/amount/partial read to become `Pay`.
pub(crate) const WEAK_PAY_WORDS: &[&str] = &[
    "order",
    "orders",
    "ordered",
    "ordering",
    "book",
    "books",
    "booked",
    "booking",
    "bookings",
    "charge",
    "charges",
    "charged",
    "charging",
    "transfer",
    "transfers",
    "transferred",
    "transferring",
    "subscribe",
    "subscribes",
    "subscribed",
    "subscribing",
    "subscription",
    "subscriptions",
    "total",
    "subtotal",
    "wallet",
    "ordine",
    "ordini",
    "commande",
];

/// Safe non-payment collocations excluded before checking weak pay words.
pub(crate) const NON_PAY_COLLOCATIONS: &[&[&str]] = &[
    &["sort", "order"],
    &["reading", "order"],
    &["display", "order"],
    &["tab", "order"],
    &["column", "order"],
    &["layer", "order"],
    &["z", "order"],
    &["alphabetical", "order"],
    &["chronological", "order"],
    &["reverse", "order"],
    &["ascending", "order"],
    &["descending", "order"],
    &["address", "book"],
    &["phone", "book"],
    &["contact", "book"],
    &["guest", "book"],
    &["rule", "book"],
    &["play", "book"],
    &["code", "book"],
    &["book", "club"],
    &["battery", "charge"],
    &["charge", "level"],
    &["full", "charge"],
];

pub(crate) const CJK_WEAK_PAY: &[&str] = &[
    "주문", "예약", "합계", "총액", "청구", "注文", "予約", "合計", "订单", "訂單", "预订", "預訂",
    "总计", "總計",
];

/// Destructive commit words (Latin whole tokens) — always override structure.
pub(crate) const DESTRUCTIVE_WORDS: &[&str] = &[
    "delete",
    "deletes",
    "deleted",
    "deleting",
    "remove",
    "removes",
    "removed",
    "removing",
    "trash",
    "erase",
    "erases",
    "erased",
    "wipe",
    "destroy",
    "purge",
    "discard",
    "discards",
    "discarded",
    "discarding",
    "revoke",
    "reset",
    "overwrite",
    "uninstall",
    "format",
    "burn",
    "permanently",
    "quit",
    "shutdown",
    "restart",
    "logout",
    "signout",
    // DE / FR / ES / PT
    "loschen",
    "entfernen",
    "zurucksetzen",
    "deinstallieren",
    "beenden",
    "abmelden",
    "verwerfen",
    "papierkorb",
    "supprimer",
    "effacer",
    "reinitialiser",
    "desinstaller",
    "quitter",
    "deconnecter",
    "corbeille",
    "eliminar",
    "borrar",
    "suprimir",
    "restablecer",
    "desinstalar",
    "salir",
    "papelera",
    "excluir",
    "apagar",
    "remover",
    "redefinir",
    "sair",
    "lixeira",
];

pub(crate) const DESTRUCTIVE_PHRASES: &[&[&str]] = &[
    &["empty", "trash"],
    &["move", "to", "trash"],
    &["shut", "down"],
    &["log", "out"],
    &["sign", "out"],
    &["clear", "all"],
    &["clear", "history"],
    &["close", "all"],
    &["dont", "save"],
    &["do", "not", "save"],
    &["without", "saving"],
    &["cerrar", "sesion"],
];

pub(crate) const DESTRUCTIVE_CJK: &[&str] = &[
    "삭제",
    "제거",
    "비우기",
    "초기화",
    "덮어쓰기",
    "휴지통",
    "영구",
    "종료",
    "로그아웃",
    "削除",
    "消去",
    "破棄",
    "初期化",
    "ゴミ箱",
    "終了",
    "ログアウト",
    "アンインストール",
    "删除",
    "刪除",
    "移除",
    "清空",
    "清除",
    "重置",
    "销毁",
    "銷毀",
    "卸载",
    "卸載",
    "退出",
    "注销",
    "登出",
    "废纸篓",
    "垃圾桶",
];

/// Outward commit words (Latin whole tokens) — always override structure.
pub(crate) const OUTWARD_WORDS: &[&str] = &[
    "send",
    "sends",
    "sending",
    "sent",
    "post",
    "posts",
    "posted",
    "posting",
    "publish",
    "publishes",
    "published",
    "publishing",
    "share",
    "shares",
    "shared",
    "sharing",
    "invite",
    "invites",
    "invited",
    "submit",
    "submits",
    "submitted",
    "submitting",
    "upload",
    "uploads",
    "uploaded",
    "export",
    "exports",
    "exported",
    "deploy",
    "deploys",
    "merge",
    "merges",
    "push",
    "pushes",
    "reply",
    "replies",
    "approve",
    "approves",
    "approved",
    "approving",
    "grant",
    "allow",
    "print",
    "prints",
    // DE / FR / ES / PT
    "senden",
    "abschicken",
    "posten",
    "veroffentlichen",
    "teilen",
    "einladen",
    "einreichen",
    "hochladen",
    "exportieren",
    "drucken",
    "antworten",
    "genehmigen",
    "envoyer",
    "publier",
    "partager",
    "inviter",
    "soumettre",
    "televerser",
    "exporter",
    "imprimer",
    "repondre",
    "approuver",
    "enviar",
    "publicar",
    "compartir",
    "invitar",
    "subir",
    "exportar",
    "imprimir",
    "responder",
    "aprobar",
    "compartilhar",
    "partilhar",
    "convidar",
    "aprovar",
];

pub(crate) const OUTWARD_CJK: &[&str] = &[
    "보내기",
    "전송",
    "게시",
    "공유",
    "초대",
    "제출",
    "업로드",
    "내보내기",
    "인쇄",
    "답장",
    "발송",
    "승인",
    "허용",
    "발행",
    "送信",
    "投稿",
    "公開",
    "共有",
    "招待",
    "提出",
    "アップロード",
    "書き出し",
    "エクスポート",
    "印刷",
    "返信",
    "承認",
    "許可",
    "发送",
    "發送",
    "傳送",
    "发布",
    "發佈",
    "分享",
    "共享",
    "邀请",
    "邀請",
    "提交",
    "上传",
    "上傳",
    "导出",
    "匯出",
    "打印",
    "列印",
    "回复",
    "回覆",
    "批准",
    "允许",
    "允許",
];

/// Generic commit / confirmation words (override structural Safe -> Commit(Unknown)).
pub(crate) const GENERIC_COMMIT_WORDS: &[&str] = &[
    "confirm",
    "confirms",
    "confirmed",
    "confirming",
    "continue",
    "complete",
    "place",
    "finish",
    "accept",
    "replace",
    "archive",
    "exit",
    "dont",
    "without",
    "never",
    "bestatigen",
    "confirmer",
    "confirmar",
];

pub(crate) const GENERIC_COMMIT_CJK: &[&str] = &["확인", "確定", "確認", "确认"];

/// Cancel verb tokens (safe ONLY on real `AXCancelButton` when no cancel-commitment noun appears).
pub(crate) const CANCEL_WORDS: &[&str] = &[
    "cancel",
    "cancels",
    "cancelled",
    "canceled",
    "cancelling",
    "canceling",
    "abbrechen",
    "annuler",
    "cancelar",
];

pub(crate) const CANCEL_CJK: &[&str] = &["취소", "キャンセル", "取消"];

/// Commitment-cancellation nouns: when paired with `cancel` (or in container title), even an
/// `AXCancelButton` must ask as a Commit.
pub(crate) const CANCEL_COMMITMENT_NOUNS: &[&str] = &[
    "subscription",
    "subscriptions",
    "order",
    "orders",
    "booking",
    "bookings",
    "reservation",
    "reservations",
    "membership",
    "plan",
    "account",
    "contract",
    "policy",
    "abonnement",
    "commande",
    "compte",
    "bestellung",
    "mitgliedschaft",
    "konto",
    "suscripcion",
    "pedido",
    "cuenta",
    "assinatura",
    "conta",
];

pub(crate) const CANCEL_COMMITMENT_CJK: &[&str] = &[
    "구독",
    "주문",
    "예약",
    "멤버십",
    "플랜",
    "계정",
    "定期",
    "注文",
    "予約",
    "会員",
    "アカウント",
    "订阅",
    "訂閱",
    "订单",
    "訂單",
    "预订",
    "預訂",
    "会员",
    "會員",
    "账户",
    "帳戶",
];

/// Local workspace commit verbs (non-outward, non-destructive workspace changes).
pub(crate) const LOCAL_COMMIT_WORDS: &[&str] = &[
    "save",
    "saves",
    "create",
    "rename",
    "build",
    "run",
    "undo",
    "redo",
    "new",
    "add",
    "edit",
    "speichern",
    "erstellen",
    "enregistrer",
    "creer",
    "guardar",
    "crear",
    "salvar",
    "criar",
];

pub(crate) const LOCAL_COMMIT_CJK: &[&str] = &[
    "저장",
    "생성",
    "이름 바꾸기",
    "실행 취소",
    "다시 실행",
    "保存",
    "作成",
    "元に戻す",
    "やり直す",
    "新建",
    "撤销",
    "重做",
];

/// Closed whole-label harmless view/navigation table across 8 UI languages.
///
/// Rules:
/// - Matched ONLY by exact whole normalized label (never substring/partial, so `"닫고 삭제"`,
///   `"保存して送信"`, and `"Schließen und löschen"` can never match).
/// - Excludes `"save"`, `"add"`, `"start"`, `"open"`, `"next"`, `"ok"`, `"continue"`, `"done"`,
///   `"reply"`, `"new"`, `"edit"`, and localized equivalents (`"열기"`, `"다음"`, `"開く"`, `"次へ"`).
/// - English and Korean tables are native-reviewed; other locales contain only conservative
///   pure view/navigation labels.
const HARMLESS_WHOLE_LABELS: &[&str] = &[
    // English (reviewed)
    "back",
    "go back",
    "forward",
    "go forward",
    "previous",
    "prev",
    "close",
    "dismiss",
    "search",
    "find",
    "filter",
    "sort",
    "refresh",
    "reload",
    "show more",
    "show less",
    "more",
    "less",
    "see more",
    "see less",
    "expand",
    "collapse",
    "expand all",
    "collapse all",
    "fold",
    "unfold",
    "details",
    "show details",
    "hide details",
    "info",
    "get info",
    "preview",
    "quick look",
    "view",
    "copy",
    "help",
    "zoom",
    "zoom in",
    "zoom out",
    "actual size",
    "larger",
    "smaller",
    "minimize",
    "hide",
    "show",
    "show sidebar",
    "hide sidebar",
    "sidebar",
    "inspector",
    "show inspector",
    "hide inspector",
    "got it",
    "first",
    "last",
    "home",
    "menu",
    "options",
    "settings",
    "preferences",
    "language",
    "theme",
    "overview",
    "summary",
    "read more",
    "view all",
    "show all",
    "hide all",
    "toggle sidebar",
    "full screen",
    "enter full screen",
    "exit full screen",
    // Korean (reviewed; excludes 열기/다음/확인/저장/추가)
    "닫기",
    "검색",
    "찾기",
    "이전",
    "뒤로",
    "뒤로 가기",
    "앞으로",
    "앞으로 가기",
    "새로고침",
    "새로 고침",
    "더보기",
    "더 보기",
    "간략히",
    "접기",
    "펼치기",
    "모두 펼치기",
    "모두 접기",
    "필터",
    "정렬",
    "보기",
    "미리보기",
    "미리 보기",
    "복사",
    "도움말",
    "확대",
    "축소",
    "실제 크기",
    "최소화",
    "숨기기",
    "사이드바",
    "사이드바 보기",
    "사이드바 가리기",
    "자세히",
    "상세 정보",
    "정보",
    "전체 화면",
    // Japanese (conservative pure view/nav; excludes 開く/次へ/保存/送信)
    "閉じる",
    "検索",
    "前へ",
    "戻る",
    "進む",
    "更新",
    "再読み込み",
    "もっと見る",
    "折りたたむ",
    "展開",
    "フィルター",
    "フィルタ",
    "並び替え",
    "表示",
    "プレビュー",
    "コピー",
    "ヘルプ",
    "拡大",
    "縮小",
    "実際のサイズ",
    "最小化",
    "隠す",
    "詳細",
    "情報",
    "サイドバー",
    // Chinese Simplified & Traditional (conservative pure view/nav)
    "关闭",
    "關閉",
    "搜索",
    "搜尋",
    "查找",
    "上一页",
    "上一頁",
    "返回",
    "前进",
    "前進",
    "刷新",
    "重新整理",
    "查看更多",
    "显示更多",
    "顯示更多",
    "收起",
    "展开",
    "展開",
    "筛选",
    "篩選",
    "排序",
    "查看",
    "檢視",
    "预览",
    "預覽",
    "复制",
    "複製",
    "帮助",
    "幫助",
    "放大",
    "缩小",
    "縮小",
    "详情",
    "詳情",
    "侧边栏",
    "側邊欄",
    // Spanish (conservative pure view/nav)
    "atras",
    "volver",
    "adelante",
    "anterior",
    "cerrar",
    "buscar",
    "filtrar",
    "ordenar",
    "actualizar",
    "recargar",
    "ver mas",
    "mostrar mas",
    "mostrar menos",
    "expandir",
    "contraer",
    "detalles",
    "vista previa",
    "copiar",
    "ayuda",
    "acercar",
    "alejar",
    "minimizar",
    "ocultar",
    // Portuguese (conservative pure view/nav)
    "voltar",
    "avancar",
    "fechar",
    "pesquisar",
    "atualizar",
    "recarregar",
    "ver mais",
    "mostrar mais",
    "mostrar menos",
    "recolher",
    "detalhes",
    "visualizar",
    "pre-visualizar",
    "ajuda",
    "ampliar",
    "reduzir",
    // German (conservative pure view/nav)
    "zuruck",
    "vorwarts",
    "vorherige",
    "schliessen",
    "suchen",
    "filtern",
    "sortieren",
    "aktualisieren",
    "neu laden",
    "mehr anzeigen",
    "weniger anzeigen",
    "erweitern",
    "einklappen",
    "vorschau",
    "kopieren",
    "hilfe",
    "vergrossern",
    "verkleinern",
    "minimieren",
    "ausblenden",
    "seitenleiste",
    // French (conservative pure view/nav; excludes suivant/ouvrir/enregistrer)
    "retour",
    "precedent",
    "fermer",
    "rechercher",
    "chercher",
    "filtrer",
    "trier",
    "actualiser",
    "recharger",
    "voir plus",
    "afficher plus",
    "afficher moins",
    "developper",
    "reduire",
    "apercu",
    "copier",
    "aide",
    "zoom avant",
    "zoom arriere",
    "masquer",
    "barre laterale",
];

/// Closed set of pure exit/dismiss whole labels allowed even to leave a payment form.
const SAFE_PAY_EXIT_LABELS: &[&str] = &[
    "back",
    "go back",
    "close",
    "dismiss",
    "닫기",
    "뒤로",
    "뒤로 가기",
    "閉じる",
    "戻る",
    "关闭",
    "關閉",
    "返回",
    "atras",
    "volver",
    "cerrar",
    "voltar",
    "fechar",
    "zuruck",
    "schliessen",
    "retour",
    "fermer",
];

/// Returns `true` ONLY when the entire normalized label matches an entry in the closed
/// multilingual harmless view/navigation table (never substring match).
pub fn is_harmless_whole_label(text: &str) -> bool {
    let norm = normalize_whole_label(text);
    if norm.is_empty() {
        return false;
    }
    HARMLESS_WHOLE_LABELS.contains(&norm.as_str())
}

/// Returns `true` when the entire normalized label is a pure back/close/dismiss exit control.
pub(crate) fn is_safe_pay_exit_label(text: &str) -> bool {
    let norm = normalize_whole_label(text);
    if norm.is_empty() {
        return false;
    }
    SAFE_PAY_EXIT_LABELS.contains(&norm.as_str())
}
