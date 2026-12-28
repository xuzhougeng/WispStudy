//! A word from the system when no window of the app is in front: an issue of 简报 came out (`bulletins.rs`). On macOS it is the
//! Notification Center's, which only an app in a bundle may speak through (a build run from the terminal says nothing
//! there), and the person is asked by the system before the first one; on Windows a balloon from the tray. Elsewhere nothing.

/// Have the system ask the person whether notifications are welcome; when they turn on what sends them, not before.
pub fn ask() {
    #[cfg(target_os = "macos")]
    mac::ask();
}

pub fn say(title: &str, body: &str) {
    #[cfg(target_os = "macos")]
    mac::say(title, body);
    #[cfg(target_os = "windows")]
    windows::say(title, body);
    #[cfg(not(any(target_os = "macos", target_os = "windows")))]
    let _ = (title, body);
}

#[cfg(target_os = "macos")]
mod mac {
    use block2::RcBlock;
    use objc2::rc::Retained;
    use objc2::runtime::{AnyClass, AnyObject, Bool};
    use objc2::{msg_send, sel};
    use objc2_foundation::{NSBundle, NSError, NSString};

    #[link(name = "UserNotifications", kind = "framework")]
    unsafe extern "C" {}

    /// `UNAuthorizationOptionSound | UNAuthorizationOptionAlert`.
    const WELCOME: usize = 1 << 1 | 1 << 2;

    /// The app's notification center; `None` outside a bundle, where asking for it raises an exception.
    fn center() -> Option<Retained<AnyObject>> {
        let bundle = NSBundle::mainBundle();
        bundle.bundleIdentifier()?;
        if !bundle.bundlePath().to_string().ends_with(".app") { return None }
        let class = AnyClass::get(c"UNUserNotificationCenter")?;
        // SAFETY: a class method without arguments that hands back the shared center.
        unsafe { msg_send![class, currentNotificationCenter] }
    }

    pub fn ask() {
        let Some(center) = center() else { return };
        let answered = RcBlock::new(|_: Bool, _: *mut NSError| {});
        // SAFETY: the options are the framework's constants and the block has the signature it documents.
        let () = unsafe { msg_send![&*center, requestAuthorizationWithOptions: WELCOME, completionHandler: &*answered] };
    }

    pub fn say(title: &str, body: &str) {
        let Some(center) = center() else { return };
        let (Some(content), Some(request)) = (AnyClass::get(c"UNMutableNotificationContent"), AnyClass::get(c"UNNotificationRequest")) else { return };
        if !request.metaclass().responds_to(sel!(requestWithIdentifier:content:trigger:)) { return }
        let id = NSString::from_str(&wisp_core::model::new_id("N"));
        // SAFETY: `new` gives an object of its own; the setters copy the strings; a request without a trigger is
        // delivered at once, and the handler may be null.
        unsafe {
            let content: Retained<AnyObject> = msg_send![content, new];
            let () = msg_send![&*content, setTitle: &*NSString::from_str(title)];
            let () = msg_send![&*content, setBody: &*NSString::from_str(body)];
            let request: Retained<AnyObject> = msg_send![request, requestWithIdentifier: &*id, content: &*content, trigger: None::<&AnyObject>];
            let () = msg_send![&*center, addNotificationRequest: &*request, withCompletionHandler: None::<&block2::Block<dyn Fn(*mut NSError)>>];
        }
    }
}

#[cfg(target_os = "windows")]
mod windows {
    use windows_sys::Win32::UI::Shell::{NIF_ICON, NIF_INFO, NIIF_NONE, NIM_ADD, NIM_DELETE, NOTIFYICONDATAW, Shell_NotifyIconW};
    use windows_sys::Win32::UI::WindowsAndMessaging::{CreateWindowExW, DestroyWindow, HWND_MESSAGE, IDI_APPLICATION, LoadIconW};

    fn put(text: &str, into: &mut [u16]) {
        let room = into.len() - 1;
        // Not half of a character made of two units.
        let mut at = 0;
        for c in text.chars() {
            if at + c.len_utf16() > room { break }
            at += c.encode_utf16(&mut into[at..]).len();
        }
        into[at] = 0;
    }

    /// The balloon hangs from an icon of its own, which goes again with it: the tray's icon is its crate's.
    pub fn say(title: &str, body: &str) {
        let (title, body) = (title.to_string(), body.to_string());
        std::thread::spawn(move || {
            let class: Vec<u16> = "STATIC\0".encode_utf16().collect();
            // SAFETY: a message-only window of a system class, made and destroyed on this thread; the structure is
            // zeroed, says its own size, and outlives the calls.
            unsafe {
                let hwnd = CreateWindowExW(0, class.as_ptr(), std::ptr::null(), 0, 0, 0, 0, 0, HWND_MESSAGE, std::ptr::null_mut(), std::ptr::null_mut(), std::ptr::null());
                if hwnd.is_null() { return }
                let mut data: NOTIFYICONDATAW = std::mem::zeroed();
                data.cbSize = std::mem::size_of::<NOTIFYICONDATAW>() as u32;
                data.hWnd = hwnd;
                data.uID = 1;
                data.uFlags = NIF_ICON | NIF_INFO;
                data.hIcon = LoadIconW(std::ptr::null_mut(), IDI_APPLICATION);
                data.dwInfoFlags = NIIF_NONE;
                put(&title, &mut data.szInfoTitle);
                put(&body, &mut data.szInfo);
                Shell_NotifyIconW(NIM_ADD, &data);
                std::thread::sleep(std::time::Duration::from_secs(12));
                Shell_NotifyIconW(NIM_DELETE, &data);
                DestroyWindow(hwnd);
            }
        });
    }
}
