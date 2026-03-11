//! Binary name normalization for lookups.

/// Strip path (last component only), strip .exe on Windows, lowercase.
pub fn normalize_bin(input: &str) -> String {
    let name = input
        .rsplit(|c| c == '/' || c == '\\')
        .next()
        .unwrap_or(input);
    let name = if std::env::consts::OS == "windows" && name.to_lowercase().ends_with(".exe") {
        name[..name.len().saturating_sub(4)].trim_end_matches(' ')
    } else {
        name
    };
    name.to_lowercase()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lowercase() {
        assert_eq!(normalize_bin("ZSH"), "zsh");
    }

    #[test]
    fn strip_path() {
        assert_eq!(normalize_bin("/usr/bin/zsh"), "zsh");
        #[cfg(not(windows))]
        assert_eq!(normalize_bin("/usr/bin/git"), "git");
        #[cfg(windows)]
        assert_eq!(normalize_bin("C:\\Program Files\\git\\bin\\git.exe"), "git");
    }
}
