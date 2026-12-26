//! EternalMonitor4CSP fork: the window list the host sends for
//! [`MORE_WINDOWS`](super::MORE_WINDOWS), which describes the exchange.
//! A child of `control`, which re-exports it, so that merging upstream's
//! control messages stays easy.

use super::{truncated, truncated_name, Reader, WireError, MAX_NAME_LEN};

pub const WINDOW_ACTION_LIST: u16 = 1;
pub const WINDOW_ACTION_MOVE: u16 = 2;
pub const WINDOW_ACTION_OPEN_HOST: u16 = 3;
/// Layout version of a [`PacketType::WindowList`](super::PacketType::WindowList) body.
pub const WINDOW_LIST_VERSION: u8 = 1;
/// Most windows one list holds; the rest are left out.
pub const WINDOW_LIST_MAX: u8 = 64;
/// Longest window title sent, in UTF-8 bytes (cut on a char boundary).
pub const WINDOW_TITLE_MAX: usize = 160;
/// [`WindowEntry::flags`]: the window is already on the iPad's screen.
pub const WINDOW_ON_SCREEN: u8 = 1 << 0;
/// [`WindowEntry::flags`]: the window is minimized.
pub const WINDOW_MINIMIZED: u8 = 1 << 1;
/// [`WindowEntry::flags`]: a dialog or palette of another window in the
/// list, not a window of its own.
pub const WINDOW_DIALOG: u8 = 1 << 2;

/// One open window, as one datagram of a list.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WindowEntry {
    /// The id from the iPad's request.
    pub list_id: u16,
    /// Windows in the list; 0 with an empty `app` and `title` for a list
    /// with none.
    pub count: u8,
    /// Below `count`, front-most window first.
    pub index: u8,
    pub flags: u8,
    /// The program, at most [`MAX_NAME_LEN`](super::MAX_NAME_LEN) bytes.
    pub app: String,
    /// At most [`WINDOW_TITLE_MAX`] bytes.
    pub title: String,
}

/// What became of a [`WINDOW_ACTION_MOVE`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[repr(u8)]
pub enum WindowMoveStatus {
    /// On the iPad's screen and in front.
    Moved = 0,
    /// Closed since the list was made, or the list is not the latest.
    Gone = 1,
    /// The window belongs to a program running as administrator, which a
    /// host without those rights may not move.
    Denied = 2,
    /// Windows did not move it.
    Failed = 3,
    /// The host shows nothing on the iPad right now.
    NoScreen = 4,
}

impl WindowMoveStatus {
    fn from_u8(value: u8) -> Option<Self> {
        Some(match value {
            0 => Self::Moved,
            1 => Self::Gone,
            2 => Self::Denied,
            3 => Self::Failed,
            4 => Self::NoScreen,
            _ => return None,
        })
    }
}

/// Host → client, [`PacketType::WindowList`](super::PacketType::WindowList).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum WindowListMessage {
    Entry(WindowEntry),
    Moved {
        list_id: u16,
        index: u8,
        status: WindowMoveStatus,
    },
}

const WINDOW_KIND_ENTRY: u8 = 0;
const WINDOW_KIND_MOVED: u8 = 1;

/// The datagrams of one list: an empty one still says so.
pub fn window_list_messages(
    list_id: u16,
    windows: &[(u8, String, String)],
) -> Vec<WindowListMessage> {
    let count = windows.len().min(usize::from(WINDOW_LIST_MAX));
    if count == 0 {
        return vec![WindowListMessage::Entry(WindowEntry {
            list_id,
            count: 0,
            index: 0,
            flags: 0,
            app: String::new(),
            title: String::new(),
        })];
    }
    windows[..count]
        .iter()
        .enumerate()
        .map(|(index, (flags, app, title))| {
            WindowListMessage::Entry(WindowEntry {
                list_id,
                count: count as u8,
                index: index as u8,
                flags: *flags,
                app: truncated_name(app).to_string(),
                title: truncated(title, WINDOW_TITLE_MAX).to_string(),
            })
        })
        .collect()
}

/// Appends the body of a [`PacketType::WindowList`](super::PacketType::WindowList).
pub(super) fn encode_window_list(message: &WindowListMessage, body: &mut Vec<u8>) {
    match message {
        WindowListMessage::Entry(e) => {
            let app = truncated_name(&e.app);
            let title = truncated(&e.title, WINDOW_TITLE_MAX);
            body.extend_from_slice(&[WINDOW_LIST_VERSION, WINDOW_KIND_ENTRY]);
            body.extend_from_slice(&e.list_id.to_le_bytes());
            body.extend_from_slice(&[e.count, e.index, e.flags, 0]);
            body.push(app.len() as u8);
            body.extend_from_slice(app.as_bytes());
            body.push(title.len() as u8);
            body.extend_from_slice(title.as_bytes());
        }
        WindowListMessage::Moved {
            list_id,
            index,
            status,
        } => {
            body.extend_from_slice(&[WINDOW_LIST_VERSION, WINDOW_KIND_MOVED]);
            body.extend_from_slice(&list_id.to_le_bytes());
            body.extend_from_slice(&[*index, *status as u8]);
        }
    }
}

pub(super) fn parse_window_list(r: &mut Reader) -> Result<WindowListMessage, WireError> {
    if r.u8()? != WINDOW_LIST_VERSION {
        return Err(WireError::InvalidField("window_list_version"));
    }
    let kind = r.u8()?;
    let list_id = r.u16()?;
    if list_id == 0 {
        return Err(WireError::InvalidField("list_id"));
    }
    match kind {
        WINDOW_KIND_ENTRY => {
            let count = r.u8()?;
            let index = r.u8()?;
            let flags = r.u8()?;
            let _reserved = r.u8()?;
            let app = r.name(MAX_NAME_LEN)?;
            let title = r.name(WINDOW_TITLE_MAX)?;
            if count > WINDOW_LIST_MAX
                || (count > 0 && index >= count)
                || (count == 0 && index != 0)
            {
                return Err(WireError::InvalidField("window_index"));
            }
            Ok(WindowListMessage::Entry(WindowEntry {
                list_id,
                count,
                index,
                flags,
                app,
                title,
            }))
        }
        WINDOW_KIND_MOVED => Ok(WindowListMessage::Moved {
            list_id,
            index: r.u8()?,
            status: WindowMoveStatus::from_u8(r.u8()?)
                .ok_or(WireError::InvalidField("window_move_status"))?,
        }),
        _ => Err(WireError::InvalidField("window_list_kind")),
    }
}

#[cfg(test)]
mod tests {
    use super::super::{
        encode_control, parse_control, ControlMessage, CONTROL_HEADER_SIZE, MAX_NAME_LEN,
    };
    use super::*;

    #[test]
    fn a_window_list_cuts_long_names_caps_its_length_and_says_when_empty() {
        let empty = window_list_messages(9, &[]);
        assert_eq!(
            empty,
            vec![WindowListMessage::Entry(WindowEntry {
                list_id: 9,
                count: 0,
                index: 0,
                flags: 0,
                app: String::new(),
                title: String::new(),
            })]
        );
        let windows: Vec<_> = (0..70)
            .map(|i| (0u8, "a".repeat(80), format!("{i}{}", "あ".repeat(100))))
            .collect();
        let list = window_list_messages(9, &windows);
        assert_eq!(list.len(), usize::from(WINDOW_LIST_MAX));
        for (i, message) in list.into_iter().enumerate() {
            let datagram = encode_control(1, 1, &ControlMessage::WindowList(message));
            assert!(datagram.len() <= crate::v2::MAX_DGRAM_SIZE);
            let (_, ControlMessage::WindowList(WindowListMessage::Entry(entry))) =
                parse_control(&datagram).unwrap()
            else {
                panic!("not an entry");
            };
            assert_eq!(
                (entry.count, usize::from(entry.index)),
                (WINDOW_LIST_MAX, i)
            );
            assert_eq!(entry.app.len(), MAX_NAME_LEN);
            assert!(entry.title.len() <= WINDOW_TITLE_MAX);
            assert!(entry.title.starts_with(&i.to_string()));
        }
    }

    #[test]
    fn window_lists_reject_a_zero_id_bad_indices_kinds_statuses_and_versions() {
        let entry = |count, index| {
            encode_control(
                1,
                1,
                &ControlMessage::WindowList(WindowListMessage::Entry(WindowEntry {
                    list_id: 4,
                    count,
                    index,
                    flags: 0,
                    app: "a".into(),
                    title: "t".into(),
                })),
            )
        };
        assert!(parse_control(&entry(2, 1)).is_ok());
        for (count, index) in [(2, 2), (0, 1), (WINDOW_LIST_MAX + 1, 0)] {
            assert_eq!(
                parse_control(&entry(count, index)).unwrap_err(),
                WireError::InvalidField("window_index")
            );
        }
        let good = entry(2, 1);
        let mut zero_id = good.clone();
        zero_id[CONTROL_HEADER_SIZE + 2..CONTROL_HEADER_SIZE + 4].copy_from_slice(&[0, 0]);
        assert_eq!(
            parse_control(&zero_id).unwrap_err(),
            WireError::InvalidField("list_id")
        );
        let mut version = good.clone();
        version[CONTROL_HEADER_SIZE] = 2;
        assert!(parse_control(&version).is_err());
        let mut kind = good;
        kind[CONTROL_HEADER_SIZE + 1] = 7;
        assert!(parse_control(&kind).is_err());
        let mut moved = encode_control(
            1,
            1,
            &ControlMessage::WindowList(WindowListMessage::Moved {
                list_id: 4,
                index: 0,
                status: WindowMoveStatus::Moved,
            }),
        );
        let last = moved.len() - 1;
        moved[last] = 9;
        assert_eq!(
            parse_control(&moved).unwrap_err(),
            WireError::InvalidField("window_move_status")
        );
    }
}
