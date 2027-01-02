//! A picture of a window, and the text in it, for apps whose controls say too little.
//! Taken only when asked, kept only in memory. Needs the Screen Recording permission.

use std::ffi::c_void;
use std::sync::Once;
use std::sync::mpsc;
use std::time::Duration;

use block2::RcBlock;
use noyce_core::desktop::Rect;
use objc2::rc::{Allocated, Retained};
use objc2::runtime::{AnyClass, AnyObject};
use objc2::{AnyThread, msg_send};
use objc2_core_foundation::{CFRetained, CGPoint, CGRect, CGSize};
use objc2_core_graphics::{
    CGBitmapContextCreate, CGBitmapContextCreateImage, CGColorSpace, CGContext, CGImage,
    CGImageAlphaInfo, CGMainDisplayID, CGPreflightScreenCaptureAccess,
    CGRequestScreenCaptureAccess, CGWindowImageOption, CGWindowListOption,
};
use objc2_foundation::{NSArray, NSDictionary};
use objc2_vision::{
    VNImageRequestHandler, VNRecognizeTextRequest, VNRequest, VNRequestTextRecognitionLevel,
};

use super::super::macos_rules::{self as rules, SCREEN_RECORDING};
use super::list::{Found, on_top_of};
use crate::Error;
use crate::desktop::{OcrLine, Picture};

/// Longest ScreenCaptureKit may take for each of its two answers.
const CAPTURE_WAIT: Duration = Duration::from_secs(3);

fn failed(call: &'static str) -> Error {
    Error::DesktopOs { call, code: 0 }
}

/// Whether the person allowed pictures of the screen.
pub(super) fn may() -> bool {
    CGPreflightScreenCaptureAccess()
}

/// Asks the person to allow pictures of the screen. macOS shows its own question the first
/// time only; every time, Noyce is put in the list of the settings page, where the person
/// can switch it on. It does not wait for the answer.
pub(super) fn ask() {
    CGRequestScreenCaptureAccess();
}

fn allowed() -> Result<(), Error> {
    static ASK: Once = Once::new();
    if may() {
        return Ok(());
    }
    // Asked when computer use is turned on; for a Noyce where it was on before that, also
    // when a picture is first wanted, once.
    ASK.call_once(ask);
    Err(Error::DesktopPermission(SCREEN_RECORDING))
}

/// An object handed over by ScreenCaptureKit's own thread.
struct Handed<T>(Option<T>);
// SAFETY: used only for a shareable content list and an image, which do not change once made,
// are given to one thread only, and have atomic reference counts.
unsafe impl<T> Send for Handed<T> {}

/// Takes the picture with ScreenCaptureKit, which macOS 14 and newer ask for. It is looked up
/// while running: a program linked to it would not start on older systems. None when it is
/// not there or gave nothing.
fn kit_image(window: u32, width: i32, height: i32) -> Option<CFRetained<CGImage>> {
    const KIT: &std::ffi::CStr =
        c"/System/Library/Frameworks/ScreenCaptureKit.framework/ScreenCaptureKit";
    // SAFETY: loads a system library by its full path; it is never unloaded.
    if unsafe { libc::dlopen(KIT.as_ptr(), libc::RTLD_LAZY) }.is_null() {
        return None;
    }
    let manager = AnyClass::get(c"SCScreenshotManager")?;
    let content_class = AnyClass::get(c"SCShareableContent")?;
    let filter_class = AnyClass::get(c"SCContentFilter")?;
    let config_class = AnyClass::get(c"SCStreamConfiguration")?;
    // ScreenCaptureKit stops a program that has no connection to the window server yet.
    let _ = CGMainDisplayID();

    let (tx, rx) = mpsc::channel();
    let got = RcBlock::new(move |content: *mut AnyObject, _error: *mut AnyObject| {
        // SAFETY: null or a live object of this call, which `retain` keeps.
        let _ = tx.send(Handed(unsafe { Retained::retain(content) }));
    });
    // SAFETY: a class method of SCShareableContent since macOS 12.3, with the argument types
    // of its header; the block is copied by the callee.
    let () = unsafe {
        msg_send![
            content_class,
            getShareableContentExcludingDesktopWindows: true,
            onScreenWindowsOnly: false,
            completionHandler: &*got
        ]
    };
    let content = rx.recv_timeout(CAPTURE_WAIT).ok()?.0?;

    // SAFETY: properties and initializers of these classes with the types of their headers;
    // all of them exist where SCScreenshotManager does (macOS 14).
    let (filter, config) = unsafe {
        let windows: Retained<NSArray<AnyObject>> = msg_send![&*content, windows];
        let ours = windows.to_vec().into_iter().find(|w| {
            let id: u32 = msg_send![&**w, windowID];
            id == window
        })?;
        let filter: Allocated<AnyObject> = msg_send![filter_class, alloc];
        let filter: Retained<AnyObject> =
            msg_send![filter, initWithDesktopIndependentWindow: &*ours];
        let scale: f32 = msg_send![&*filter, pointPixelScale];
        let pixels = |points: i32| (points as f32 * scale.max(1.0)).round() as usize;
        let config: Retained<AnyObject> = msg_send![config_class, new];
        let () = msg_send![&*config, setWidth: pixels(width)];
        let () = msg_send![&*config, setHeight: pixels(height)];
        let () = msg_send![&*config, setShowsCursor: false];
        let () = msg_send![&*config, setIgnoreShadowsSingleWindow: true];
        (filter, config)
    };

    let (tx, rx) = mpsc::channel();
    let taken = RcBlock::new(move |image: *mut CGImage, _error: *mut AnyObject| {
        // SAFETY: null or a live image of this call, which `retain` keeps.
        let image = std::ptr::NonNull::new(image).map(|i| unsafe { CFRetained::retain(i) });
        let _ = tx.send(Handed(image));
    });
    // SAFETY: a class method of SCScreenshotManager with the argument types of its header.
    let () = unsafe {
        msg_send![
            manager,
            captureImageWithFilter: &*filter,
            configuration: &*config,
            completionHandler: &*taken
        ]
    };
    rx.recv_timeout(CAPTURE_WAIT).ok()?.0
}

/// As [`kit_image`], for macOS 13 and older, where this is the way to do it.
#[allow(deprecated)]
fn list_image(window: u32) -> Option<CFRetained<CGImage>> {
    // A null rectangle: the window's own size.
    let own_size = CGRect {
        origin: CGPoint {
            x: f64::INFINITY,
            y: f64::INFINITY,
        },
        size: CGSize {
            width: 0.0,
            height: 0.0,
        },
    };
    objc2_core_graphics::CGWindowListCreateImage(
        own_size,
        CGWindowListOption::OptionIncludingWindow,
        window,
        CGWindowImageOption::BoundsIgnoreFraming | CGWindowImageOption::BestResolution,
    )
}

/// One window of `width` by `height` points, at the full resolution of its screen.
fn image(window: u32, width: i32, height: i32) -> Option<CFRetained<CGImage>> {
    kit_image(window, width, height)
        .or_else(|| list_image(window))
        .filter(|i| CGImage::width(Some(i)) > 0 && CGImage::height(Some(i)) > 0)
}

/// The window's picture with what its app shows on top of it (a sheet, a popover, an open menu)
/// drawn in, each where it is on the screen and cut at the window's edges: the picture is what
/// the person sees of the app, and nothing of another app. One that cannot be drawn is left
/// out; the window itself is still worth having.
fn with_on_top(found: &Found, base: CFRetained<CGImage>) -> CFRetained<CGImage> {
    let over: Vec<(CFRetained<CGImage>, Rect)> = on_top_of(found)
        .into_iter()
        .filter_map(|(id, at)| Some((image(id, at.w, at.h)?, at)))
        .collect();
    if over.is_empty() {
        return base;
    }
    let window = found.info.bounds;
    let (width, height) = (CGImage::width(Some(&base)), CGImage::height(Some(&base)));
    let across = width as f64 / f64::from(window.w);
    let down = height as f64 / f64::from(window.h);
    // Heights count from the bottom here.
    let place = |at: Rect| CGRect {
        origin: CGPoint {
            x: f64::from(at.x - window.x) * across,
            y: f64::from(window.y + window.h - at.y - at.h) * down,
        },
        size: CGSize {
            width: f64::from(at.w) * across,
            height: f64::from(at.h) * down,
        },
    };
    let drawn = CGColorSpace::new_device_rgb().and_then(|space| {
        // SAFETY: no buffer is passed, so the context makes and owns its pixels.
        let context = unsafe {
            CGBitmapContextCreate(
                std::ptr::null_mut(),
                width,
                height,
                8,
                0,
                Some(&space),
                CGImageAlphaInfo::PremultipliedLast.0,
            )
        }?;
        CGContext::draw_image(Some(&context), place(window), Some(&base));
        for (image, at) in &over {
            CGContext::draw_image(Some(&context), place(*at), Some(image));
        }
        CGBitmapContextCreateImage(Some(&context))
    });
    drawn.unwrap_or(base)
}

/// The whole window at the full resolution of its screen, and the asked part in points.
fn grab(found: &Found, region: Option<Rect>) -> Result<(CFRetained<CGImage>, Rect), Error> {
    allowed()?;
    if !found.on_screen {
        return Err(Error::DesktopNoSession(
            "The window is minimized or on another Space, so there is nothing to take a picture of.",
        ));
    }
    let Rect { w, h, .. } = found.info.bounds;
    let part = rules::part(w, h, region).ok_or(failed("capture (empty region)"))?;
    let id = found.info.window.0 as u32;
    let image = image(id, w, h).ok_or(failed("SCScreenshotManager"))?;
    Ok((with_on_top(found, image), part))
}

/// One pixel for each point, so that a place in the picture is a place in the window.
pub(super) fn capture(found: &Found, region: Option<Rect>) -> Result<Picture, Error> {
    let (image, part) = grab(found, region)?;
    let (width, height) = (part.w as usize, part.h as usize);
    let mut rgba = vec![0u8; width * height * 4];
    let space = CGColorSpace::new_device_rgb().ok_or(failed("CGColorSpaceCreateDeviceRGB"))?;
    // SAFETY: `rgba` holds `height` rows of `width * 4` bytes and outlives the context, which
    // is dropped before `rgba` is used again.
    let context = unsafe {
        CGBitmapContextCreate(
            rgba.as_mut_ptr().cast::<c_void>(),
            width,
            height,
            8,
            width * 4,
            Some(&space),
            CGImageAlphaInfo::PremultipliedLast.0,
        )
    }
    .ok_or(failed("CGBitmapContextCreate"))?;
    // The whole window is drawn, moved so that only the asked part lands in the picture.
    // Heights count from the bottom here.
    let window = found.info.bounds;
    let place = CGRect {
        origin: CGPoint {
            x: -f64::from(part.x),
            y: -f64::from(window.h - part.y - part.h),
        },
        size: CGSize {
            width: f64::from(window.w),
            height: f64::from(window.h),
        },
    };
    CGContext::draw_image(Some(&context), place, Some(&image));
    drop(context);
    for px in rgba.as_chunks_mut::<4>().0 {
        px[3] = 255;
    }
    Ok(Picture {
        rgba,
        width: part.w as u32,
        height: part.h as u32,
    })
}

pub(super) fn ocr(found: &Found, region: Option<Rect>) -> Result<Vec<OcrLine>, Error> {
    let (image, part) = grab(found, region)?;
    // Read at full resolution: small text is lost at one pixel a point.
    let window = found.info.bounds;
    let across = CGImage::width(Some(&image)) as f64 / f64::from(window.w);
    let down = CGImage::height(Some(&image)) as f64 / f64::from(window.h);
    let cut = CGRect {
        origin: CGPoint {
            x: f64::from(part.x) * across,
            y: f64::from(part.y) * down,
        },
        size: CGSize {
            width: f64::from(part.w) * across,
            height: f64::from(part.h) * down,
        },
    };
    let image = CGImage::with_image_in_rect(Some(&image), cut)
        .ok_or(failed("CGImageCreateWithImageInRect"))?;

    let request = VNRecognizeTextRequest::new();
    request.setRecognitionLevel(VNRequestTextRecognitionLevel::Accurate);
    request.setUsesLanguageCorrection(true);
    // macOS 13 and newer find the language themselves; older ones read English.
    if request
        .class()
        .responds_to(objc2::sel!(setAutomaticallyDetectsLanguage:))
    {
        request.setAutomaticallyDetectsLanguage(true);
    }
    // SAFETY: the image is alive and the options are an empty dictionary.
    let handler = unsafe {
        VNImageRequestHandler::initWithCGImage_options(
            VNImageRequestHandler::alloc(),
            &image,
            &NSDictionary::new(),
        )
    };
    let requests: Retained<NSArray<VNRequest>> = NSArray::from_slice(&[request.as_ref()]);
    handler
        .performRequests_error(&requests)
        .map_err(|e| Error::DesktopOs {
            call: "VNImageRequestHandler",
            code: e.code() as i32,
        })?;
    let mut lines = Vec::new();
    for line in request.results().iter().flat_map(|r| r.to_vec()) {
        let Some(best) = line.topCandidates(1).to_vec().into_iter().next() else {
            continue;
        };
        let text = best.string().to_string();
        // SAFETY: a plain property of a live observation.
        let at = unsafe { line.boundingBox() };
        if !text.trim().is_empty() {
            lines.push(OcrLine {
                text,
                bounds: rules::text_bounds(
                    part,
                    at.origin.x,
                    at.origin.y,
                    at.size.width,
                    at.size.height,
                ),
            });
        }
    }
    Ok(lines)
}
