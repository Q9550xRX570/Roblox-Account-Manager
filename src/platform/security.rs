//! Administrator rights, signatures of programs and locks other programs respect.

#[cfg(test)]
pub use super::fake::{FileLock, NamedMutex, TrustedProgram, is_admin, restart_as_admin, signer_of};
#[cfg(not(test))]
pub use super::system::{FileLock, NamedMutex, TrustedProgram, is_admin, restart_as_admin, signer_of};

/// Puts an argument into a command line so the program gets it unchanged.
pub fn quote(argument: &str) -> String {
    if !argument.is_empty() && !argument.contains([' ', '\t', '"']) {
        return argument.to_owned();
    }
    let mut result = String::from('"');
    let mut backslashes = 0;
    for letter in argument.chars() {
        if letter == '\\' {
            backslashes += 1;
            continue;
        }
        // Backslashes only mean something else in front of a quotation mark.
        let count = if letter == '"' { backslashes * 2 + 1 } else { backslashes };
        result.extend(std::iter::repeat_n('\\', count));
        result.push(letter);
        backslashes = 0;
    }
    result.extend(std::iter::repeat_n('\\', backslashes * 2));
    result.push('"');
    result
}

#[cfg(test)]
mod quote_tests {
    use super::*;

    #[test]
    fn arguments_arrive_unchanged() {
        assert_eq!(quote("--data-dir"), "--data-dir");
        assert_eq!(quote(""), "\"\"");
        assert_eq!(quote(r"C:\My Data\"), r#""C:\My Data\\""#);
        assert_eq!(quote(r#"a "b" c"#), r#""a \"b\" c""#);
        assert_eq!(quote(r#"a \" c"#), r#""a \\\" c""#);
    }
}
