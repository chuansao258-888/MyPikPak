use std::io::ErrorKind;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum ChainLink {
    Io(ErrorKind),
    Reqwest { is_connect: bool, is_timeout: bool },
}

pub(super) fn cause_from_links(links: impl IntoIterator<Item = ChainLink>) -> &'static str {
    let links: Vec<ChainLink> = links.into_iter().collect();
    if links
        .iter()
        .any(|link| matches!(link, ChainLink::Io(ErrorKind::InvalidData)))
    {
        return "tls";
    }
    if links.iter().any(|link| {
        matches!(
            link,
            ChainLink::Reqwest {
                is_connect: true,
                ..
            }
        )
    }) {
        return "connect";
    }
    if links.iter().any(|link| match link {
        ChainLink::Io(ErrorKind::TimedOut) => true,
        ChainLink::Reqwest { is_timeout, .. } => *is_timeout,
        ChainLink::Io(_) => false,
    }) {
        return "timeout";
    }
    if links.iter().any(|link| {
        matches!(
            link,
            ChainLink::Io(
                ErrorKind::ConnectionReset | ErrorKind::ConnectionAborted | ErrorKind::BrokenPipe
            )
        )
    }) {
        return "reset";
    }
    if links
        .iter()
        .any(|link| matches!(link, ChainLink::Io(ErrorKind::UnexpectedEof)))
    {
        return "closed_early";
    }
    "other"
}

fn link_of(error: &(dyn std::error::Error + 'static)) -> Option<ChainLink> {
    if let Some(reqwest) = error.downcast_ref::<reqwest::Error>() {
        return Some(ChainLink::Reqwest {
            is_connect: reqwest.is_connect(),
            is_timeout: reqwest.is_timeout(),
        });
    }
    if let Some(io) = error.downcast_ref::<std::io::Error>() {
        return Some(ChainLink::Io(io.kind()));
    }
    None
}

pub(super) fn cause(error: &(dyn std::error::Error + 'static)) -> &'static str {
    cause_from_links(
        std::iter::successors(Some(error), |current| current.source()).filter_map(link_of),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[derive(Debug)]
    struct Wrapper(Option<Box<dyn std::error::Error + 'static>>);

    impl std::fmt::Display for Wrapper {
        fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
            f.write_str("synthetic")
        }
    }

    impl std::error::Error for Wrapper {
        fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
            self.0
                .as_deref()
                .map(|error| error as &(dyn std::error::Error + 'static))
        }
    }

    fn chain(kind: ErrorKind) -> Wrapper {
        Wrapper(Some(Box::new(std::io::Error::from(kind))))
    }

    #[test]
    fn cause_classifies_synthetic_chains_for_every_cause() {
        let io_cases = [
            (ErrorKind::InvalidData, "tls"),
            (ErrorKind::TimedOut, "timeout"),
            (ErrorKind::ConnectionReset, "reset"),
            (ErrorKind::ConnectionAborted, "reset"),
            (ErrorKind::BrokenPipe, "reset"),
            (ErrorKind::UnexpectedEof, "closed_early"),
            (ErrorKind::Other, "other"),
        ];
        for (kind, expected) in io_cases {
            assert_eq!(cause(&chain(kind)), expected, "{kind:?}");
        }
        let nested = Wrapper(Some(Box::new(Wrapper(Some(Box::new(
            std::io::Error::from(ErrorKind::UnexpectedEof),
        ))))));
        assert_eq!(cause(&nested), "closed_early");
        assert_eq!(cause(&Wrapper(None)), "other");

        let link_cases: Vec<(Vec<ChainLink>, &str)> = vec![
            (vec![ChainLink::Io(ErrorKind::InvalidData)], "tls"),
            (
                vec![
                    ChainLink::Reqwest {
                        is_connect: true,
                        is_timeout: false,
                    },
                    ChainLink::Io(ErrorKind::InvalidData),
                ],
                "tls",
            ),
            (
                vec![
                    ChainLink::Reqwest {
                        is_connect: true,
                        is_timeout: false,
                    },
                    ChainLink::Io(ErrorKind::ConnectionRefused),
                ],
                "connect",
            ),
            (vec![ChainLink::Io(ErrorKind::TimedOut)], "timeout"),
            (
                vec![ChainLink::Reqwest {
                    is_connect: false,
                    is_timeout: true,
                }],
                "timeout",
            ),
            (vec![ChainLink::Io(ErrorKind::ConnectionReset)], "reset"),
            (vec![ChainLink::Io(ErrorKind::ConnectionAborted)], "reset"),
            (vec![ChainLink::Io(ErrorKind::BrokenPipe)], "reset"),
            (
                vec![ChainLink::Io(ErrorKind::UnexpectedEof)],
                "closed_early",
            ),
            (vec![ChainLink::Io(ErrorKind::Other)], "other"),
            (vec![], "other"),
        ];
        for (links, expected) in link_cases {
            assert_eq!(cause_from_links(links), expected);
        }
    }
}
