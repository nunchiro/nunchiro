//! A refusal for want of a kind of work ends with the command that was typed and the flag in its place: only the command
//! line knows the words.

fn quoted(word: &str) -> String {
    let plain = |c: char| c.is_ascii_alphanumeric() || "_-./:=,@%+".contains(c);
    if !word.is_empty() && word.chars().all(plain) {
        return word.into();
    }
    format!("'{}'", word.replace('\'', r"'\''"))
}

pub fn with_command(refusal: String, args: &[String]) -> String {
    if !refusal.starts_with("work_needed: ") {
        return refusal;
    }
    let own = args.iter().position(|a| a == "--").unwrap_or(args.len());
    let mut variable = false;
    let mut words: Vec<String> = vec![];
    for word in &args[..own] {
        let hide = std::mem::replace(&mut variable, word == "--env");
        words.push(match word.split_once('=') {
            // The refusal lands in logs and transcripts; a variable can hold a secret.
            Some((key, _)) if hide => format!("{}=...", quoted(key)),
            _ => quoted(word),
        });
    }
    words.push("--work <kind>".into());
    words.extend(args[own..].iter().map(|word| quoted(word)));
    format!(
        "{refusal}\nThe same command with a kind:\n  nunchiro {}",
        words.join(" ")
    )
}
