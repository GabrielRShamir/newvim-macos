//! The one line the user edits before connecting: `user@host:folder`.

/// Where to open a remote folder.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Address {
    pub user: String,
    pub host: String,
    pub folder: String,
}

impl Address {
    /// The line offered for editing: the remembered or local user, the peer, the home folder.
    pub fn suggest(user: &str, host: &str) -> String {
        format!("{user}@{host}:~")
    }

    /// Parse `user@host:folder`. The folder may be left out (home) and may contain colons.
    pub fn parse(line: &str) -> Result<Address, &'static str> {
        let line = line.trim();
        let (user, rest) = line.split_once('@').ok_or("Write it as user@host:folder")?;
        let (host, folder) = rest.split_once(':').unwrap_or((rest, "~"));
        // Both end up as `ssh` arguments and the host as a file name: no leading `-`
        // (it would read as an option), no path separators.
        let plain = |name: &str, extra: &str| {
            name.starts_with(|c: char| c.is_ascii_alphanumeric())
                && name
                    .chars()
                    .all(|c| c.is_ascii_alphanumeric() || extra.contains(c))
        };
        if !plain(user, "._-") {
            return Err("The user name before @ is missing or has unusual characters");
        }
        if !plain(host, ".-") {
            return Err("The host after @ is missing or has unusual characters");
        }
        let folder = if folder.trim().is_empty() {
            "~"
        } else {
            folder.trim()
        };
        Ok(Address {
            user: user.into(),
            host: host.into(),
            folder: folder.into(),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_what_it_suggests() {
        let line = Address::suggest("ana", "devbox.example.ts.net");
        assert_eq!(
            Address::parse(&line),
            Ok(Address {
                user: "ana".into(),
                host: "devbox.example.ts.net".into(),
                folder: "~".into()
            })
        );
    }

    #[test]
    fn folder_is_optional_and_may_contain_colons() {
        assert_eq!(Address::parse("ana@box").unwrap().folder, "~");
        assert_eq!(Address::parse("ana@box:").unwrap().folder, "~");
        assert_eq!(
            Address::parse(" ana@box:/srv/a:b ").unwrap().folder,
            "/srv/a:b"
        );
    }

    #[test]
    fn says_what_is_missing() {
        assert!(Address::parse("box:/srv").is_err());
        assert!(Address::parse("@box:/srv").is_err());
        assert!(Address::parse("ana@:/srv").is_err());
        assert!(Address::parse("ana smith@box").is_err());
        assert!(Address::parse("ana@-oProxyCommand=x").is_err());
        assert!(Address::parse("-l@box").is_err());
        assert!(Address::parse("ana@../../etc").is_err());
    }
}
