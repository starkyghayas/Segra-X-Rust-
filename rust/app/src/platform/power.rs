#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PowerEvent {
    Suspend,
    Resume,
}

#[cfg(any(windows, test))]
pub fn power_event_from_system_type(event_type: u32) -> Option<PowerEvent> {
    match event_type {
        0x4 => Some(PowerEvent::Suspend),
        0x12 => Some(PowerEvent::Resume),
        _ => None,
    }
}

#[cfg(windows)]
mod windows {
    use super::{PowerEvent, power_event_from_system_type};
    use std::ffi::c_void;
    use std::sync::mpsc::{self, Receiver, Sender, TryRecvError};
    use std::sync::{Mutex, OnceLock};
    use windows_sys::Win32::System::Power::{
        DEVICE_NOTIFY_SUBSCRIBE_PARAMETERS, PowerRegisterSuspendResumeNotification,
        PowerUnregisterSuspendResumeNotification,
    };
    use windows_sys::Win32::UI::WindowsAndMessaging::DEVICE_NOTIFY_CALLBACK;

    static EVENT_SENDER: OnceLock<Mutex<Option<Sender<PowerEvent>>>> = OnceLock::new();

    #[derive(Debug, Clone, Copy, PartialEq, Eq)]
    pub enum PowerMonitorStartError {
        AlreadyRunning,
        RegistrationFailed(u32),
        LockPoisoned,
    }

    impl std::fmt::Display for PowerMonitorStartError {
        fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
            match self {
                Self::AlreadyRunning => formatter.write_str("power monitor is already running"),
                Self::RegistrationFailed(error) => {
                    write!(
                        formatter,
                        "power notification registration failed ({error})"
                    )
                }
                Self::LockPoisoned => formatter.write_str("power monitor event lock is poisoned"),
            }
        }
    }

    impl std::error::Error for PowerMonitorStartError {}

    pub struct PowerMonitor {
        registration: usize,
        receiver: Receiver<PowerEvent>,
    }

    impl PowerMonitor {
        pub fn start() -> Result<Self, PowerMonitorStartError> {
            let (sender, receiver) = mpsc::channel();
            let event_sender = EVENT_SENDER.get_or_init(|| Mutex::new(None));
            {
                let mut registered_sender = event_sender
                    .lock()
                    .map_err(|_| PowerMonitorStartError::LockPoisoned)?;
                if registered_sender.is_some() {
                    return Err(PowerMonitorStartError::AlreadyRunning);
                }
                *registered_sender = Some(sender);
            }

            let mut parameters = DEVICE_NOTIFY_SUBSCRIBE_PARAMETERS {
                Callback: Some(on_power_event),
                Context: std::ptr::null_mut(),
            };
            let mut registration = std::ptr::null_mut();
            // SAFETY: `parameters` has the documented callback structure and remains live for
            // the duration of this registration call. The callback is static and uses a
            // process-global channel protected by a mutex.
            let error = unsafe {
                PowerRegisterSuspendResumeNotification(
                    DEVICE_NOTIFY_CALLBACK,
                    (&mut parameters as *mut DEVICE_NOTIFY_SUBSCRIBE_PARAMETERS).cast(),
                    &mut registration,
                )
            };
            if error != 0 {
                if let Ok(mut registered_sender) = event_sender.lock() {
                    *registered_sender = None;
                }
                return Err(PowerMonitorStartError::RegistrationFailed(error));
            }

            Ok(Self {
                registration: registration as usize,
                receiver,
            })
        }

        pub fn try_recv(&self) -> Result<PowerEvent, TryRecvError> {
            self.receiver.try_recv()
        }
    }

    impl Drop for PowerMonitor {
        fn drop(&mut self) {
            // SAFETY: this handle came from a successful registration and is unregistered once.
            unsafe {
                PowerUnregisterSuspendResumeNotification(self.registration as isize);
            }
            if let Some(event_sender) = EVENT_SENDER.get()
                && let Ok(mut registered_sender) = event_sender.lock()
            {
                *registered_sender = None;
            }
        }
    }

    unsafe extern "system" fn on_power_event(
        _context: *const c_void,
        event_type: u32,
        _setting: *const c_void,
    ) -> u32 {
        let Some(event) = power_event_from_system_type(event_type) else {
            return 0;
        };
        if let Some(event_sender) = EVENT_SENDER.get()
            && let Ok(registered_sender) = event_sender.lock()
            && let Some(sender) = registered_sender.as_ref()
        {
            let _ = sender.send(event);
        }
        0
    }

    pub use PowerMonitor as NativePowerMonitor;
}

#[cfg(windows)]
pub use windows::NativePowerMonitor as PowerMonitor;

#[cfg(test)]
mod tests {
    use super::{PowerEvent, power_event_from_system_type};

    #[test]
    fn suspend_type_maps_to_a_suspend_event() {
        assert_eq!(power_event_from_system_type(0x4), Some(PowerEvent::Suspend));
    }

    #[test]
    fn automatic_resume_is_reported_without_user_input() {
        assert_eq!(power_event_from_system_type(0x12), Some(PowerEvent::Resume));
    }

    #[test]
    fn unrelated_power_events_are_ignored() {
        assert_eq!(power_event_from_system_type(0x7), None);
    }
}
