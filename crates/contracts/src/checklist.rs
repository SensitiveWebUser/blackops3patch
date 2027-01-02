// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 The BlackOps3Patch Authors

use core::fmt;

pub const PREFIX: &str = "protect: ";
pub const VERDICT_LEAD: &str = "protect: checklist v";
pub const FORMAT_VERSION: u32 = 1;
pub const MODULE: &str = "lifecycle::live";

const OFF: &str = "off";
const ACTIVE: &str = " active";
const NOT_ACTIVE: &str = " NOT ACTIVE: ";
const NOT_LOCAL: &str = " skipped: game or patch folder is not local";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Row<'a, R = &'a str> {
    pub id: &'a str,
    pub state: RowState<'a, R>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RowState<'a, R = &'a str> {
    Off,
    Active { mode: &'a str },
    NotActive { mode: &'a str, reason: R },
    NotLocal { mode: &'a str },
}

impl<R: fmt::Display> fmt::Display for Row<'_, R> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{PREFIX}{} ", self.id)?;
        match &self.state {
            RowState::Off => f.write_str(OFF),
            RowState::Active { mode } => write!(f, "{mode}{ACTIVE}"),
            RowState::NotActive { mode, reason } => write!(f, "{mode}{NOT_ACTIVE}{reason}"),
            RowState::NotLocal { mode } => write!(f, "{mode}{NOT_LOCAL}"),
        }
    }
}

impl<'a> Row<'a> {
    pub fn parse(line: &'a str) -> Option<Self> {
        let (id, rest) = line.strip_prefix(PREFIX)?.split_once(' ')?;
        if !is_id(id) {
            return None;
        }
        let state = if rest == OFF {
            RowState::Off
        } else if let Some((mode, reason)) = rest.split_once(NOT_ACTIVE) {
            RowState::NotActive { mode, reason }
        } else if let Some(mode) = rest.strip_suffix(ACTIVE) {
            RowState::Active { mode }
        } else {
            RowState::NotLocal {
                mode: rest.strip_suffix(NOT_LOCAL)?,
            }
        };
        Some(Row { id, state })
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Verdict {
    AllActive {
        counted: u32,
        off: u32,
    },
    NotActive {
        not_active: u32,
        counted: u32,
        online_refused: bool,
    },
}

const ALL: &str = "all ";
const ALL_ACTIVE: &str = " protections active (";
const OFF_BY_CONF: &str = " off by conf)";
const OF: &str = " of ";
const SOME_NOT_ACTIVE: &str = " NOT ACTIVE; online play ";
const REFUSED: &str = "refused";
const UNAFFECTED: &str = "unaffected";

impl fmt::Display for Verdict {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{VERDICT_LEAD}{FORMAT_VERSION}: ")?;
        match *self {
            Verdict::AllActive { counted, off } => {
                write!(f, "{ALL}{counted}{ALL_ACTIVE}{off}{OFF_BY_CONF}")
            }
            Verdict::NotActive {
                not_active,
                counted,
                online_refused,
            } => {
                let online = if online_refused { REFUSED } else { UNAFFECTED };
                write!(f, "{not_active}{OF}{counted}{SOME_NOT_ACTIVE}{online}")
            }
        }
    }
}

impl Verdict {
    /// The format version of a verdict line, and its verdict when the rest reads as one.
    pub fn parse(line: &str) -> Option<(u32, Option<Self>)> {
        let (version, rest) = line.strip_prefix(VERDICT_LEAD)?.split_once(": ")?;
        let version = digits(version)?.parse().unwrap_or(u32::MAX);
        Some((version, Self::parse_text(rest)))
    }

    fn parse_text(text: &str) -> Option<Self> {
        if let Some(rest) = text.strip_prefix(ALL) {
            let (counted, rest) = rest.split_once(ALL_ACTIVE)?;
            return Some(Verdict::AllActive {
                counted: number(counted)?,
                off: number(rest.strip_suffix(OFF_BY_CONF)?)?,
            });
        }
        let (not_active, rest) = text.split_once(OF)?;
        let (counted, online) = rest.split_once(SOME_NOT_ACTIVE)?;
        Some(Verdict::NotActive {
            not_active: number(not_active)?,
            counted: number(counted)?,
            online_refused: match online {
                REFUSED => true,
                UNAFFECTED => false,
                _ => return None,
            },
        })
    }
}

fn digits(s: &str) -> Option<&str> {
    (!s.is_empty() && s.bytes().all(|b| b.is_ascii_digit())).then_some(s)
}

fn number(s: &str) -> Option<u32> {
    digits(s)?.parse().ok()
}

fn is_id(s: &str) -> bool {
    s.split_once('-').is_some_and(|(area, n)| {
        !area.is_empty() && area.bytes().all(|b| b.is_ascii_uppercase()) && digits(n).is_some()
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    const ROWS: [(Row<'static>, &str); 4] = [
        (
            Row {
                id: "NET-042",
                state: RowState::Off,
            },
            "protect: NET-042 off",
        ),
        (
            Row {
                id: "NET-034",
                state: RowState::Active { mode: "enforce" },
            },
            "protect: NET-034 enforce active",
        ),
        (
            Row {
                id: "NET-045",
                state: RowState::NotActive {
                    mode: "observe",
                    reason: "its worker is not active",
                },
            },
            "protect: NET-045 observe NOT ACTIVE: its worker is not active",
        ),
        (
            Row {
                id: "CFG-017",
                state: RowState::NotLocal { mode: "observe" },
            },
            "protect: CFG-017 observe skipped: game or patch folder is not local",
        ),
    ];

    const VERDICTS: [(Verdict, &str); 3] = [
        (
            Verdict::AllActive {
                counted: 22,
                off: 2,
            },
            "protect: checklist v1: all 22 protections active (2 off by conf)",
        ),
        (
            Verdict::NotActive {
                not_active: 1,
                counted: 20,
                online_refused: true,
            },
            "protect: checklist v1: 1 of 20 NOT ACTIVE; online play refused",
        ),
        (
            Verdict::NotActive {
                not_active: 3,
                counted: u32::MAX,
                online_refused: false,
            },
            "protect: checklist v1: 3 of 4294967295 NOT ACTIVE; online play unaffected",
        ),
    ];

    #[test]
    fn lead_and_version_are_the_published_form() {
        assert_eq!(VERDICT_LEAD, "protect: checklist v");
        assert_eq!(FORMAT_VERSION, 1);
        assert_eq!(MODULE, "lifecycle::live");
        assert!(VERDICT_LEAD.starts_with(PREFIX));
    }

    #[test]
    fn rows_are_the_published_text_and_read_back() {
        for (row, text) in ROWS {
            assert_eq!(row.to_string(), text);
            assert_eq!(Row::parse(text), Some(row));
        }
    }

    #[test]
    fn verdicts_are_the_published_text_and_read_back() {
        for (verdict, text) in VERDICTS {
            assert_eq!(verdict.to_string(), text);
            assert_eq!(Verdict::parse(text), Some((FORMAT_VERSION, Some(verdict))));
            assert_eq!(Row::parse(text), None);
        }
    }

    #[test]
    fn other_text_is_no_row() {
        for bad in [
            "NET-034 enforce active",
            "protect: NET-034",
            "protect: NET-034 offline",
            "protect: NET-034 last 5s: checked 4, passed 1",
            "protect: net-034 enforce active",
            "protect: NET-x enforce active",
            "protect: modes TST-001=observe(beta)",
        ] {
            assert_eq!(Row::parse(bad), None, "{bad:?}");
        }
    }

    #[test]
    fn a_verdict_of_another_version_or_a_broken_one_is_told_apart() {
        let all = "all 1 protections active (0 off by conf)";
        for (version, want) in [("2", 2), ("99999999999", u32::MAX)] {
            let read = Verdict::parse(&format!("{VERDICT_LEAD}{version}: {all}"));
            assert_eq!(read.map(|(v, _)| v), Some(want));
        }
        for bad in ["all 2", "all 2 protections active (0 off)", "1 of 2"] {
            let read = Verdict::parse(&format!("{VERDICT_LEAD}1: {bad}"));
            assert_eq!(read, Some((1, None)), "{bad:?}");
        }
        assert_eq!(Verdict::parse(&format!("{VERDICT_LEAD}x: {all}")), None);
        assert_eq!(Verdict::parse(all), None);
    }
}
