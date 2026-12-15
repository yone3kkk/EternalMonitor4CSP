//! EternalMonitor4CSP fork: the synthetic Windows touch device the iPad's
//! fingers reach CLIP STUDIO PAINT through (see `fingers`).

use tracing::warn;
use windows::Win32::Foundation::{POINT, RECT};
use windows::Win32::UI::Controls::{
    CreateSyntheticPointerDevice, DestroySyntheticPointerDevice, HSYNTHETICPOINTERDEVICE,
    POINTER_FEEDBACK_NONE, POINTER_TYPE_INFO, POINTER_TYPE_INFO_0,
};
use windows::Win32::UI::Input::Pointer::{
    InjectSyntheticPointerInput, POINTER_FLAGS, POINTER_FLAG_CANCELED, POINTER_FLAG_DOWN,
    POINTER_FLAG_INCONTACT, POINTER_FLAG_INRANGE, POINTER_FLAG_PRIMARY, POINTER_FLAG_UP,
    POINTER_FLAG_UPDATE, POINTER_INFO, POINTER_TOUCH_INFO,
};
use windows::Win32::UI::WindowsAndMessaging::{
    PT_TOUCH, TOUCH_MASK_CONTACTAREA, TOUCH_MASK_PRESSURE,
};

use super::fingers::{TouchContact, TouchEdge};

/// Created at the first finger, kept for the host's life: creating a
/// pointer device is slow, and Windows lists each one.
#[derive(Debug, Default)]
pub(crate) struct TouchDevice {
    handle: Option<HSYNTHETICPOINTERDEVICE>,
    failed: bool,
    refused_logged: bool,
}

// SAFETY: the handle is used only from the input thread that owns the relay.
unsafe impl Send for TouchDevice {}

impl Drop for TouchDevice {
    fn drop(&mut self) {
        if let Some(handle) = self.handle.take() {
            unsafe { DestroySyntheticPointerDevice(handle) };
        }
    }
}

fn flags(edge: TouchEdge) -> u32 {
    let contact = POINTER_FLAG_INRANGE.0 | POINTER_FLAG_INCONTACT.0;
    match edge {
        TouchEdge::Down => contact | POINTER_FLAG_DOWN.0,
        TouchEdge::Move => contact | POINTER_FLAG_UPDATE.0,
        TouchEdge::Up => POINTER_FLAG_UP.0,
        TouchEdge::Cancel => POINTER_FLAG_UP.0 | POINTER_FLAG_CANCELED.0,
    }
}

impl TouchDevice {
    fn handle(&mut self) -> Option<HSYNTHETICPOINTERDEVICE> {
        if self.handle.is_none() && !self.failed {
            match unsafe { CreateSyntheticPointerDevice(PT_TOUCH, 2, POINTER_FEEDBACK_NONE) } {
                Ok(handle) => self.handle = Some(handle),
                Err(error) => {
                    self.failed = true;
                    warn!(%error, "Windows refused a touch device; fingers do nothing");
                }
            }
        }
        self.handle
    }

    /// One frame: `contacts` are in virtual-screen pointer coordinates and
    /// hold every finger Windows has, as it requires.
    pub(crate) fn inject(&mut self, contacts: &[TouchContact]) {
        let Some(handle) = self.handle() else {
            return;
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
        if let Err(error) = unsafe { InjectSyntheticPointerInput(handle, &infos) } {
            if !self.refused_logged {
                self.refused_logged = true;
                warn!(%error, contacts = infos.len(), "Windows refused a touch frame");
            }
        }
    }
}
