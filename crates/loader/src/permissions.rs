//! One-shot macOS permission setup for the Vinny app. Ask for consent in
//! sequence, without opening a capture device, starting a call or sharing.
use block2::RcBlock;
use dispatch2::DispatchQueue;
use objc2::{class, msg_send, runtime::Bool};
use objc2_foundation::NSString;

#[link(name = "AVFoundation", kind = "framework")]
unsafe extern "C" {
    static AVMediaTypeAudio: &'static NSString;
    static AVMediaTypeVideo: &'static NSString;
}

#[link(name = "CoreGraphics", kind = "framework")]
unsafe extern "C" {
    fn CGPreflightScreenCaptureAccess() -> bool;
    fn CGRequestScreenCaptureAccess() -> bool;
}

pub fn setup() {
    // Defer until the app runs its event loop. AVFoundation can invoke its
    // completion handler on any queue, so return to the main queue each time.
    DispatchQueue::main().exec_async(|| media(true));
}

fn media(microphone: bool) {
    let name = if microphone { "microphone" } else { "camera" };
    let next = move |granted: Bool| {
        crate::log(&format!("permissions: {name} allowed={}", granted.as_bool()));
        DispatchQueue::main().exec_async(move || if microphone { media(false) } else { screen() });
    };
    // SAFETY: The two AVFoundation constants are valid media types. These
    // selectors take NSStrings and return NSInteger or take a void (^)(BOOL)
    // completion block respectively. AVFoundation copies the escaping block.
    unsafe {
        let kind = if microphone { AVMediaTypeAudio } else { AVMediaTypeVideo };
        let device = class!(AVCaptureDevice);
        let status: isize = msg_send![device, authorizationStatusForMediaType: kind];
        if status == 0 { // AVAuthorizationStatusNotDetermined
            let completion = RcBlock::new(next);
            let _: () = msg_send![device, requestAccessForMediaType: kind, completionHandler: &*completion];
        } else {
            next(Bool::new(status == 3)); // AVAuthorizationStatusAuthorized
        }
    }
}

fn screen() {
    // SAFETY: These CoreGraphics consent APIs take no arguments.
    let allowed = unsafe { CGPreflightScreenCaptureAccess() || CGRequestScreenCaptureAccess() };
    crate::log(&format!("permissions: screen recording allowed={allowed}"));
}
