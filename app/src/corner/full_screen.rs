use codehud_core::corner::Rect;
use objc2::{MainThreadMarker, rc::Retained, runtime::AnyObject};
use objc2_app_kit::NSScreen;
use objc2_core_graphics::{
    CGWindowListCopyWindowInfo, CGWindowListOption, kCGNullWindowID, kCGWindowBounds,
    kCGWindowLayer, kCGWindowOwnerPID,
};
use objc2_foundation::{NSArray, NSDictionary, NSNumber, NSString};

use super::panel::displays;

/// How far a window may fall short of a display's edges and still fill it, in logical px.
const SLACK: f64 = 1.0;

/// Whether the app `pid` fills a display (D126's quiet mode): one of its on-screen normal
/// windows (layer 0) covers a display's full-screen area, as a native full-screen Space or a
/// borderless game does; a zoomed window leaves the menu bar and counts as not, and so does
/// the Dock's full-display window above the normal layer. On a display with a camera housing
/// a window filling the screen exactly while the Dock hides reads as full screen too, since
/// its bounds match. CodeHUD's own windows never count.
pub(crate) fn is_full_screen(pid: u32, mtm: MainThreadMarker) -> bool {
    if pid == std::process::id() {
        return false;
    }
    let areas = full_screen_areas(mtm);
    windows_of(pid)
        .into_iter()
        .any(|bounds| fills_an_area(bounds, &areas))
}

/// Each display's full-screen area, in the system's coordinates: its frame less the strip a
/// camera housing keeps above full-screen windows (the safe area's top inset).
fn full_screen_areas(mtm: MainThreadMarker) -> Vec<Rect> {
    displays(mtm)
        .into_iter()
        .zip(NSScreen::screens(mtm).iter())
        .map(|(display, screen)| below_inset(display.frame, screen.safeAreaInsets().top))
        .collect()
}

/// `frame` with its top `inset` px taken off.
fn below_inset(frame: Rect, inset: f64) -> Rect {
    Rect::new(
        frame.left(),
        frame.top() + inset,
        frame.size.width,
        (frame.size.height - inset).max(0.0),
    )
}

/// Whether `bounds` covers one of `areas` whole.
fn fills_an_area(bounds: Rect, areas: &[Rect]) -> bool {
    areas.iter().any(|area| {
        bounds.left() <= area.left() + SLACK
            && bounds.top() <= area.top() + SLACK
            && bounds.right() >= area.right() - SLACK
            && bounds.bottom() >= area.bottom() - SLACK
    })
}

/// The bounds of the on-screen normal windows app `pid` owns, in the system's coordinates (y down
/// from the main display's top edge, as [`displays`] gives them). Reading bounds, owners and
/// layers needs no screen recording permission; only window titles would.
fn windows_of(pid: u32) -> Vec<Rect> {
    let options =
        CGWindowListOption::OptionOnScreenOnly | CGWindowListOption::ExcludeDesktopElements;
    let Some(list) = CGWindowListCopyWindowInfo(options, kCGNullWindowID) else {
        return Vec::new();
    };
    let raw: *const _ = &*list;
    // SAFETY: CFArray is toll-free bridged with NSArray, and the window list is documented as
    // an array of dictionaries keyed by CFString; `list` outlives the borrow.
    let windows: &NSArray<NSDictionary<NSString, AnyObject>> = unsafe { &*raw.cast() };
    // SAFETY: the keys are CoreGraphics' constant CFStrings, toll-free bridged with NSString.
    let (owner_key, layer_key, bounds_key) = unsafe {
        (
            bridged(kCGWindowOwnerPID),
            bridged(kCGWindowLayer),
            bridged(kCGWindowBounds),
        )
    };
    windows
        .iter()
        .filter(|window| {
            number(window.objectForKey(owner_key)).map(|owner| owner as u32) == Some(pid)
        })
        .filter(|window| number(window.objectForKey(layer_key)) == Some(0.0))
        .filter_map(|window| bounds(window.objectForKey(bounds_key)?))
        .collect()
}

/// A CoreGraphics key as the NSString it is bridged to.
fn bridged<T>(key: &'static T) -> &'static NSString {
    // SAFETY: callers pass CFStrings, which are toll-free bridged with NSString.
    unsafe { &*std::ptr::from_ref(key).cast::<NSString>() }
}

/// The number in `value`, if it is one.
fn number(value: Option<Retained<AnyObject>>) -> Option<f64> {
    value?
        .downcast::<NSNumber>()
        .ok()
        .map(|value| value.doubleValue())
}

/// A window's `kCGWindowBounds` dictionary (`X`, `Y`, `Width`, `Height`) as a rectangle.
fn bounds(value: Retained<AnyObject>) -> Option<Rect> {
    let raw = Retained::as_ptr(&value);
    // SAFETY: `kCGWindowBounds` is documented as a CFDictionary of CFNumbers keyed by
    // CFString, toll-free bridged with NSDictionary; `value` outlives the borrow.
    let bounds: &NSDictionary<NSString, AnyObject> = unsafe { &*raw.cast() };
    let field = |key: &str| number(bounds.objectForKey(&NSString::from_str(key)));
    Some(Rect::new(
        field("X")?,
        field("Y")?,
        field("Width")?,
        field("Height")?,
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_full_screen_windows_fill_the_area_under_the_camera_housing_and_zoomed_ones_do_not() {
        let areas = [
            below_inset(Rect::new(0.0, 0.0, 2056.0, 1329.0), 38.0),
            below_inset(Rect::new(2056.0, -200.0, 2560.0, 1440.0), 0.0),
        ];

        let full_screen = Rect::new(0.0, 39.0, 2056.0, 1290.0);
        let borderless_game = Rect::new(0.0, 0.0, 2056.0, 1329.0);
        let external = Rect::new(2056.0, -200.0, 2560.0, 1440.0);
        let zoomed_on_external = Rect::new(2056.0, -175.0, 2560.0, 1340.0);
        let window = Rect::new(234.0, 103.0, 656.0, 422.0);

        assert!(fills_an_area(full_screen, &areas));
        assert!(fills_an_area(borderless_game, &areas));
        assert!(fills_an_area(external, &areas));
        assert!(!fills_an_area(zoomed_on_external, &areas));
        assert!(!fills_an_area(window, &areas));
    }
}
