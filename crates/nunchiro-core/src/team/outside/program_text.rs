//! Program text for an interpreter, found in the plain text of a shell command: an interpreter name and, in the same
//! call, an option that takes text, `-`, or standard input from `<` or a pipe. The scan reads through quotes and does
//! not ask where a program can stand. A script file or a module by name ends the call.
//!
//! Ceiling: only the names and options below; what a file, a module or a variable holds is not read.

/// Long options whose value may be the next word.
const VALUE: &str = "--require --import --loader --experimental-loader --env-file --conditions --input-type \
    --check-hash-based-pycs";
/// Options whose value is a name or a pattern: an interpreter name behind one starts nothing.
const NAMED_BY: &str = "-name -iname -path -S -G --name --grep --include --exclude";
/// Programs that look for a name; `git` does with some of its commands.
const SEARCH: &str = "grep egrep fgrep rg which whence type";
const GIT_SEARCH: &str = "commit log show diff";

fn listed(list: &str, word: &str) -> bool {
    list.split(' ').any(|w| w == word)
}

/// The options of an interpreter. By letter: text follows; a module follows; the rest of the word is a value; the rest
/// of the word or else the next word is a value. Last, the long options that take text.
type Options = [&'static str; 5];

fn interpreter(program: &str) -> Option<Options> {
    match program.trim_end_matches(|c: char| c.is_ascii_digit() || c == '.') {
        "python" => Some(["c", "m", "", "WXQ", ""]),
        "perl" => Some(["eE", "", "iMmFxCD", "I", ""]),
        "ruby" => Some(["e", "", "iKTWFx", "IrEC", ""]),
        "node" => Some(["ep", "", "", "rC", "--eval --print"]),
        "osascript" => Some(["e", "", "", "ls", ""]),
        _ => None,
    }
}

enum Token<'a> {
    Word(&'a str),
    /// `>`, and `<`: the next word is a file or a heredoc mark.
    Output,
    Input,
    /// Another call starts; true behind a pipe.
    Next(bool),
    /// A `|` with no space beside it: a pipe, or a character of a search pattern.
    Tight,
}

/// One unit of the scan's work; a test counts them.
fn step() {
    #[cfg(test)]
    super::tests::STEPS.with(|n| n.set(n.get() + 1));
}

fn tokens(raw: &str) -> Vec<Token<'_>> {
    let (mut out, mut start) = (Vec::new(), 0);
    let mut chars = raw.char_indices().inspect(|_| step()).peekable();
    while let Some((at, c)) = chars.next() {
        let word = &raw[start..at];
        let splits = c.is_whitespace() || "'\"\\(){},=$<>;&|`".contains(c);
        if !splits || (c == '=' && word.starts_with('-')) {
            continue;
        }
        // The number in `2>` is no word.
        if !word.is_empty() && !(c == '>' && word.bytes().all(|b| b.is_ascii_digit())) {
            out.push(Token::Word(word));
        }
        let next = chars.peek().map(|&(_, c)| c);
        match (c, next) {
            ('>', _) => {
                while chars.next_if(|(_, c)| ">&|".contains(*c)).is_some() {}
                out.push(Token::Output);
            }
            ('<', Some('(')) => out.extend([Token::Input, Token::Next(false)]),
            ('<', _) => {
                while chars.next_if(|(_, c)| "<-&".contains(*c)).is_some() {}
                out.push(Token::Input);
            }
            ('|', Some('|')) | ('$', Some('(')) => {
                chars.next();
                out.push(Token::Next(false));
            }
            ('|', _) => {
                chars.next_if(|(_, c)| *c == '&');
                let open = |c: char| c.is_whitespace() || c == '&';
                if raw[..at].ends_with(char::is_whitespace) || at == 0 || next.is_some_and(open) {
                    while chars.next_if(|(_, c)| c.is_whitespace()).is_some() {}
                    out.push(Token::Next(true));
                } else {
                    out.push(Token::Tight);
                }
            }
            ('&', Some('>')) => {}
            (';' | '&' | '\n' | '`', _) => out.push(Token::Next(false)),
            _ => {}
        }
        start = chars.peek().map_or(raw.len(), |&(at, _)| at);
    }
    out
}

/// What the scan knows of the call it is in.
#[derive(Default)]
struct Call<'a> {
    interpreter: Option<Options>,
    /// The next word is a file or the value of an option, and no word of the call.
    file: bool,
    value: bool,
    /// `<` or a pipe sends the call text; behind `xargs` and `find` a pipe does not reach the program.
    input: bool,
    piped: bool,
    pipe_taken: bool,
    git: bool,
    search: bool,
    before: Option<&'a str>,
}

impl<'a> Call<'a> {
    /// Takes the next word; true when it shows program text.
    fn word(&mut self, word: &'a str) -> bool {
        step();
        let is_value = std::mem::take(&mut self.value);
        if std::mem::take(&mut self.file) {
            return false;
        }
        if let Some(options) = self.interpreter {
            if is_value {
                return word.starts_with("data:");
            }
            if word.starts_with('-') || word == "/dev/stdin" {
                return self.option(options, word);
            }
            self.interpreter = None;
        }
        let base = word.rsplit('/').next().unwrap_or(word);
        if !self.search && !self.before.is_some_and(|w| listed(NAMED_BY, w)) {
            self.interpreter = interpreter(base);
        }
        self.git |= self.before.is_none() && base == "git";
        self.pipe_taken |= matches!(base, "xargs" | "find");
        self.search |= listed(SEARCH, base) || (self.git && listed(GIT_SEARCH, base));
        self.before = Some(word);
        false
    }

    fn option(&mut self, options: Options, word: &str) -> bool {
        let [text, module, glued, value, long_text] = options;
        if word.starts_with("--") {
            self.value = listed(VALUE, word);
            let name = word.split('=').next().unwrap_or(word);
            return listed(long_text, name) || word.contains("=data:");
        }
        // The first letter with a meaning decides.
        let known = |c: char| [text, module, glued, value].iter().any(|l| l.contains(c));
        let Some(at) = word.find(known).filter(|_| word != "/dev/stdin") else {
            return matches!(word, "-" | "/dev/stdin");
        };
        let (letter, rest) = word[at..].split_at(1);
        if module.contains(letter) {
            self.interpreter = None;
        }
        self.value = value.contains(letter) && rest.is_empty();
        text.contains(letter)
    }
}

/// Whether the command shows program text for an interpreter.
pub(super) fn marks(raw: &str) -> bool {
    // The added line end closes the last call.
    let raw = raw.replace("\\\n", " ") + "\n";
    let mut call = Call::default();
    for token in tokens(&raw) {
        let sent = call.input || (call.piped && !call.pipe_taken);
        match token {
            Token::Word(word) if call.word(word) => return true,
            Token::Word(_) => {}
            Token::Output => call.file = true,
            Token::Input if call.interpreter.is_some() => return true,
            Token::Input => (call.input, call.file) = (true, true),
            Token::Tight if call.search || call.git => {}
            Token::Next(_) | Token::Tight if sent && call.interpreter.is_some() => return true,
            Token::Next(_) | Token::Tight => {
                call = Call::default();
                call.piped = !matches!(token, Token::Next(false));
            }
        }
    }
    false
}
