use std::{
    cell::{Cell, RefCell},
    collections::HashMap,
    ptr::{self, NonNull},
    rc::Rc,
};

use block2::RcBlock;
use codehud_core::{ControllerFamily, DeviceId, InputEvent, PadButton, StickPosition};
use objc2::{
    rc::Retained,
    runtime::{NSObjectProtocol, ProtocolObject},
};
use objc2_foundation::{NSNotification, NSNotificationCenter, NSOperationQueue, NSString};
use objc2_game_controller::{
    GCController, GCControllerButtonInput, GCControllerDidConnectNotification,
    GCControllerDidDisconnectNotification, GCControllerElement, GCDevice, GCExtendedGamepad,
    GCProductCategoryDualSense, GCProductCategoryDualShock4, GCProductCategoryXboxOne,
};

type Observer = Retained<ProtocolObject<dyn NSObjectProtocol>>;

/// Where the backend sends what it reads, and the lines it logs.
pub(crate) trait Sink {
    /// One input event, at the moment it was read.
    fn input(&self, event: InputEvent);
    /// A line for the log.
    fn log(&self, line: String);
}

/// The macOS controller backend: GameController with background monitoring (M0.5), which reads
/// controllers while another app is in front. It must be started before AppKit's first
/// controller notification, and it lives as long as the app.
pub(crate) struct Controllers {
    _observers: Vec<Observer>,
}

/// Turns on background monitoring; without it GameController delivers nothing while another
/// app is in front (M0.5). Call it before anything else touches GameController.
pub(crate) fn monitor_in_background() -> bool {
    // SAFETY: a class property GameController documents for macOS 11.3 and later; setting it
    // before any controller connects is what Apple and SDL do.
    unsafe {
        GCController::setShouldMonitorBackgroundEvents(true);
        GCController::shouldMonitorBackgroundEvents()
    }
}

/// Shared between the notification blocks: the controllers seen so far.
struct Watch<S> {
    sink: Rc<S>,
    devices: RefCell<HashMap<usize, DeviceId>>,
    next: Cell<u32>,
}

impl Controllers {
    /// Watches controllers connect and go away, reads each one's buttons and right stick, and
    /// gives them to `sink`. Controllers already connected are read at once; at launch the list
    /// is usually empty and they arrive through the connect notification (M0.5).
    pub(crate) fn start<S: Sink + 'static>(sink: S) -> Self {
        let watch = Rc::new(Watch {
            sink: Rc::new(sink),
            devices: RefCell::default(),
            next: Cell::new(1),
        });
        let on_connect = {
            let watch = Rc::clone(&watch);
            RcBlock::new(move |note: NonNull<NSNotification>| {
                if let Some(controller) = controller_of(note) {
                    watch.attach(&controller);
                }
            })
        };
        let on_disconnect = {
            let watch = Rc::clone(&watch);
            RcBlock::new(move |note: NonNull<NSNotification>| {
                if let Some(controller) = controller_of(note) {
                    watch.detach(&controller);
                }
            })
        };
        let center = NSNotificationCenter::defaultCenter();
        let queue = NSOperationQueue::mainQueue();
        // SAFETY: the names are GameController's constants, the blocks take the notification
        // they are given, and the observers are kept for the life of the app.
        let observers = unsafe {
            vec![
                center.addObserverForName_object_queue_usingBlock(
                    Some(GCControllerDidConnectNotification),
                    None,
                    Some(&queue),
                    &on_connect,
                ),
                center.addObserverForName_object_queue_usingBlock(
                    Some(GCControllerDidDisconnectNotification),
                    None,
                    Some(&queue),
                    &on_disconnect,
                ),
            ]
        };
        // SAFETY: reads GameController's list of connected controllers on the main thread.
        let connected = unsafe { GCController::controllers() };
        for controller in &connected {
            watch.attach(&controller);
        }
        Self {
            _observers: observers,
        }
    }
}

impl<S: Sink + 'static> Watch<S> {
    fn attach(&self, controller: &GCController) {
        let key = key(controller);
        if self.devices.borrow().contains_key(&key) {
            return;
        }
        let device = DeviceId(self.next.get());
        self.next.set(self.next.get() + 1);
        // SAFETY: GCDevice's properties, read on the main thread.
        let (category, vendor) = unsafe { (controller.productCategory(), controller.vendorName()) };
        let family = family_of(&category);
        let vendor = vendor.map_or_else(String::new, |vendor| vendor.to_string());
        // SAFETY: the controller's extended gamepad profile, if it has one.
        let Some(pad) = (unsafe { controller.extendedGamepad() }) else {
            self.sink.log(format!(
                "controller \"{vendor}\" ({category}) has no extended gamepad; ignored"
            ));
            return;
        };
        self.devices.borrow_mut().insert(key, device);
        self.sink.log(format!(
            "controller {} connected: \"{vendor}\", {category}, {family:?}",
            device.0
        ));
        self.sink.input(InputEvent::PadConnected { device, family });
        let sink = Rc::clone(&self.sink);
        let state = RefCell::new(PadState::read(&pad));
        let handler = RcBlock::new(
            move |pad: NonNull<GCExtendedGamepad>, _element: NonNull<GCControllerElement>| {
                // SAFETY: GameController passes its live profile to its own handler.
                let now = PadState::read(unsafe { pad.as_ref() });
                for event in state.borrow_mut().changes(device, now) {
                    sink.input(event);
                }
            },
        );
        // SAFETY: the handler reads only the profile it is given; GameController copies the
        // block and calls it on the main queue, its default handler queue.
        unsafe { pad.setValueChangedHandler(RcBlock::as_ptr(&handler)) };
    }

    fn detach(&self, controller: &GCController) {
        let Some(device) = self.devices.borrow_mut().remove(&key(controller)) else {
            return;
        };
        // SAFETY: clears the handler set in `attach`.
        if let Some(pad) = unsafe { controller.extendedGamepad() } {
            unsafe { pad.setValueChangedHandler(ptr::null_mut()) };
        }
        self.sink.log(format!("controller {} went away", device.0));
        self.sink.input(InputEvent::PadDisconnected { device });
    }
}

fn controller_of(note: NonNull<NSNotification>) -> Option<Retained<GCController>> {
    // SAFETY: NSNotificationCenter passes a live notification to the block.
    let note = unsafe { note.as_ref() };
    note.object()?.downcast::<GCController>().ok()
}

fn key(controller: &GCController) -> usize {
    ptr::from_ref(controller) as usize
}

/// The family from GameController's product category: it gives no vendor id (M0.5), and it
/// names no Nintendo category, so Nintendo controllers get Xbox labels like other makers'.
fn family_of(category: &NSString) -> ControllerFamily {
    // SAFETY: GameController's string constants, valid for the life of the process.
    let (xbox, dualsense, dualshock) = unsafe {
        (
            GCProductCategoryXboxOne,
            GCProductCategoryDualSense,
            GCProductCategoryDualShock4,
        )
    };
    let is = |known: Option<&NSString>| known.is_some_and(|known| known == category);
    if is(xbox) {
        ControllerFamily::Xbox
    } else if is(dualsense) || is(dualshock) {
        ControllerFamily::PlayStation
    } else {
        ControllerFamily::Other
    }
}

/// Every button CodeHUD reads, by position, and the right stick.
#[derive(Debug, Clone, Copy, PartialEq)]
struct PadState {
    pressed: [bool; BUTTONS.len()],
    stick: StickPosition,
}

/// The buttons in the order [`PadState::read`] reads them.
const BUTTONS: [PadButton; 16] = [
    PadButton::FaceBottom,
    PadButton::FaceRight,
    PadButton::FaceLeft,
    PadButton::FaceTop,
    PadButton::LeftShoulder,
    PadButton::RightShoulder,
    PadButton::LeftTrigger,
    PadButton::RightTrigger,
    PadButton::LeftStick,
    PadButton::RightStick,
    PadButton::Menu,
    PadButton::View,
    PadButton::DpadUp,
    PadButton::DpadDown,
    PadButton::DpadLeft,
    PadButton::DpadRight,
];

impl PadState {
    fn read(pad: &GCExtendedGamepad) -> Self {
        let pressed = |button: Option<Retained<GCControllerButtonInput>>| {
            // SAFETY: reads the button's current value.
            button.is_some_and(|button| unsafe { button.isPressed() })
        };
        // SAFETY: the profile's elements, read on the main thread; the optional ones may be
        // missing on some controllers.
        unsafe {
            let dpad = pad.dpad();
            let stick = pad.rightThumbstick();
            Self {
                pressed: [
                    pressed(Some(pad.buttonA())),
                    pressed(Some(pad.buttonB())),
                    pressed(Some(pad.buttonX())),
                    pressed(Some(pad.buttonY())),
                    pressed(Some(pad.leftShoulder())),
                    pressed(Some(pad.rightShoulder())),
                    pressed(Some(pad.leftTrigger())),
                    pressed(Some(pad.rightTrigger())),
                    pressed(pad.leftThumbstickButton()),
                    pressed(pad.rightThumbstickButton()),
                    pressed(Some(pad.buttonMenu())),
                    pressed(pad.buttonOptions()),
                    pressed(Some(dpad.up())),
                    pressed(Some(dpad.down())),
                    pressed(Some(dpad.left())),
                    pressed(Some(dpad.right())),
                ],
                stick: StickPosition::new(stick.xAxis().value(), stick.yAxis().value()),
            }
        }
    }

    /// The events that take this state to `now`, then `now` becomes the state.
    fn changes(&mut self, device: DeviceId, now: Self) -> Vec<InputEvent> {
        let mut events: Vec<InputEvent> = BUTTONS
            .iter()
            .zip(self.pressed.iter().zip(now.pressed))
            .filter(|(_, (was, is))| *was != is)
            .map(|(button, (_, down))| InputEvent::PadButton {
                device,
                button: *button,
                down,
            })
            .collect();
        if now.stick != self.stick {
            events.push(InputEvent::RightStick {
                device,
                position: now.stick,
            });
        }
        *self = now;
        events
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const DEVICE: DeviceId = DeviceId(3);

    fn state(pressed: &[PadButton], x: f32, y: f32) -> PadState {
        PadState {
            pressed: BUTTONS.map(|button| pressed.contains(&button)),
            stick: StickPosition::new(x, y),
        }
    }

    #[test]
    fn test_pad_state_sends_what_changed() {
        let mut before = state(&[PadButton::FaceTop], 0.0, 0.0);

        let events = before.changes(DEVICE, state(&[PadButton::RightStick], 0.0, 0.9));

        assert_eq!(
            events,
            vec![
                InputEvent::PadButton {
                    device: DEVICE,
                    button: PadButton::FaceTop,
                    down: false
                },
                InputEvent::PadButton {
                    device: DEVICE,
                    button: PadButton::RightStick,
                    down: true
                },
                InputEvent::RightStick {
                    device: DEVICE,
                    position: StickPosition::new(0.0, 0.9)
                },
            ]
        );
        assert!(before.changes(DEVICE, before).is_empty());
    }

    #[test]
    fn test_pad_state_reads_every_button_once() {
        for (index, button) in BUTTONS.iter().enumerate() {
            assert!(!BUTTONS[index + 1..].contains(button), "{button:?} twice");
        }
    }

    #[test]
    fn test_family_comes_from_the_product_category() {
        // SAFETY: GameController's string constants.
        let xbox = unsafe { GCProductCategoryXboxOne }.expect("defined");
        let dualsense = unsafe { GCProductCategoryDualSense }.expect("defined");

        assert_eq!(family_of(xbox), ControllerFamily::Xbox);
        assert_eq!(family_of(dualsense), ControllerFamily::PlayStation);
        assert_eq!(
            family_of(&NSString::from_str("Switch Pro Controller")),
            ControllerFamily::Other
        );
    }
}
