//! EternalMonitor4CSP fork: the synthetic Windows touch device the iPad's
//! fingers reach CLIP STUDIO PAINT through (see `fingers`).

use tracing::warn;
use windows::Win32::Foundation::{ERROR_NOT_READY, POINT, RECT};
use windows::Win32::UI::Controls::{
    CreateSyntheticPointerDevice, DestroySyntheticPointerDevice, HSYNTHETICPOINTERDEVICE,
    POINTER_FEEDBACK_NONE, POINTER_TYPE_INFO, POINTER_TYPE_INFO_0,
};
use windows::Win32::UI::Input::Pointer::{
    InjectSyntheticPointerInput, POINTER_FLAGS, POINTER_FLAG_DOWN, POINTER_FLAG_INCONTACT,
    POINTER_FLAG_INRANGE, POINTER_FLAG_PRIMARY, POINTER_FLAG_UP, POINTER_FLAG_UPDATE, POINTER_INFO,
    POINTER_TOUCH_INFO,
};
use windows::Win32::UI::WindowsAndMessaging::{
    PT_TOUCH, TOUCH_MASK_CONTACTAREA, TOUCH_MASK_PRESSURE,
};

use super::fingers::{TouchContact, TouchEdge};
use super::pen_contact::{NotReadyRetry, RefusalLog};

/// Created at the first finger and kept while Windows takes its frames:
/// creating a pointer device is slow, and Windows lists each one. A refused
/// frame or a cancel ends the device (see [`TouchDevice::inject`]).
#[derive(Debug, Default)]
pub(crate) struct TouchDevice {
    handle: Option<HSYNTHETICPOINTERDEVICE>,
    failed: bool,
    retry: NotReadyRetry,
    refusals: RefusalLog<windows::core::HRESULT>,
}

// SAFETY: the handle is used only from the input thread that owns the relay.
unsafe impl Send for TouchDevice {}

impl Drop for TouchDevice {
    fn drop(&mut self) {
        self.end();
    }
}

fn flags(edge: TouchEdge) -> u32 {
    let contact = POINTER_FLAG_INRANGE.0 | POINTER_FLAG_INCONTACT.0;
    match edge {
        TouchEdge::Down => contact | POINTER_FLAG_DOWN.0,
        TouchEdge::Move => contact | POINTER_FLAG_UPDATE.0,
        // A cancel never gets here (see `inject`). A lift is the safe
        // answer if one did: it leaves no finger down.
        TouchEdge::Up | TouchEdge::Cancel => POINTER_FLAG_UP.0,
    }
}

impl TouchDevice {
    /// The device, made if there is none. After Windows refused to make
    /// one, only a finger landing asks again: a refusal can pass (the secure
    /// desktop), and asking once per touch keeps a lasting one cheap.
    fn handle(&mut self, landing: bool) -> Option<HSYNTHETICPOINTERDEVICE> {
        if self.handle.is_none() && (!self.failed || landing) {
            match unsafe { CreateSyntheticPointerDevice(PT_TOUCH, 2, POINTER_FEEDBACK_NONE) } {
                Ok(handle) => {
                    self.handle = Some(handle);
                    self.failed = false;
                }
                Err(error) => {
                    if !self.failed {
                        warn!(%error, "Windows refused a touch device; fingers do nothing for now");
                    }
                    self.failed = true;
                }
            }
        }
        self.handle
    }

    /// Gives the device back: Windows cancels every finger it held for it.
    fn end(&mut self) {
        if let Some(handle) = self.handle.take() {
            unsafe { DestroySyntheticPointerDevice(handle) };
        }
    }

    /// One frame: `contacts` are in virtual-screen pointer coordinates and
    /// hold every finger Windows has, as it requires. False when there is no
    /// device or Windows refused the frame: the device is then gone, which ends every contact Windows
    /// held for it (a refused lift would otherwise leave one down for good,
    /// as after a UAC prompt), and the caller drops the round. The next
    /// finger makes a new device.
    ///
    /// A cancel is always for every finger ([`super::fingers`]'s
    /// `cancel_all`), and ends the device too. Windows drops
    /// `POINTER_FLAG_CANCELED` from an injected lift, so a palm let go that
    /// way was a tap to the window under it (measured, 2026-12-26); only the
    /// fingers of a device that goes away end as cancelled.
    pub(crate) fn inject(&mut self, contacts: &[TouchContact]) -> bool {
        if contacts.iter().any(|c| c.edge == TouchEdge::Cancel) {
            self.end();
            return true;
        }
        let landing = contacts.iter().any(|c| c.edge == TouchEdge::Down);
        // No device holds the round's contacts: the round drops, as after a
        // refused frame, rather than send moves for a contact never down.
        let Some(handle) = self.handle(landing) else {
            return false;
        };
        let infos: Vec<POINTER_TYPE_INFO> = contacts
            .iter()
            .map(|contact| {
                let at = POINT {
                    x: contact.x,
                    y: contact.y,
                };
                let primary = if contact.slot == 0 {
                    POINTER_FLAG_PRIMARY.0
                } else {
                    0
                };
                POINTER_TYPE_INFO {
                    r#type: PT_TOUCH,
                    Anonymous: POINTER_TYPE_INFO_0 {
                        touchInfo: POINTER_TOUCH_INFO {
                            pointerInfo: POINTER_INFO {
                                pointerType: PT_TOUCH,
                                pointerId: contact.slot,
                                pointerFlags: POINTER_FLAGS(flags(contact.edge) | primary),
                                ptPixelLocation: at,
                                ..Default::default()
                            },
                            touchMask: TOUCH_MASK_CONTACTAREA | TOUCH_MASK_PRESSURE,
                            rcContact: RECT {
                                left: at.x - 4,
                                top: at.y - 4,
                                right: at.x + 4,
                                bottom: at.y + 4,
                            },
                            pressure: 512,
                            ..Default::default()
                        },
                    },
                }
            })
            .collect();
        let not_ready = windows::core::HRESULT::from_win32(ERROR_NOT_READY.0);
        let result = self.retry.call(
            || unsafe { InjectSyntheticPointerInput(handle, &infos) },
            |error| error.code() == not_ready,
        );
        let Err(error) = result else {
            return true;
        };
        // Logged at the 1st, 10th, 100th... refusal of each kind.
        if let Some(count) = self.refusals.note(error.code()) {
            warn!(
                %error,
                count,
                contacts = infos.len(),
                "Windows refused a touch frame; ending the touch device"
            );
        }
        self.end();
        false
    }
}
