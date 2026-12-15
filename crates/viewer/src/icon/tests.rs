use super::*;
use canvas::colour;
use objc2_app_kit::NSBezierPath;

/// Red, green, blue and alpha, with the origin at the top left.
fn pixel(rep: &NSBitmapImageRep, x: usize, y: usize) -> [f64; 4] {
    let colour = rep.colorAtX_y(x as isize, y as isize).expect("inside the picture");
    [colour.redComponent(), colour.greenComponent(), colour.blueComponent(), colour.alphaComponent()]
}

fn near(a: [f64; 4], b: [f64; 4]) -> bool {
    a.iter().zip(b).all(|(a, b)| (a - b).abs() < 0.03)
}

const ORANGE: u32 = 0xff8000;
const ORANGE_PIXEL: [f64; 4] = [1.0, 0.502, 0.0, 1.0];
const CLEAR: [f64; 4] = [0.0; 4];

/// An icon that is one colour up to its edges.
fn orange(side: usize) -> Vec<u8> {
    let rep = bitmap(side, |all| {
        colour(ORANGE, 1.0).setFill();
        NSBezierPath::fillRect(all);
    });
    png(&rep.unwrap()).unwrap()
}

fn composed(icon: Option<&[u8]>, side: usize) -> Retained<NSBitmapImageRep> {
    marked(icon.and_then(decoded).as_deref(), side).unwrap()
}

#[test]
fn the_badge_is_at_the_bottom_right_and_the_rest_of_the_icon_untouched() {
    let icon = orange(256);
    for side in PIXELS {
        let rep = composed(Some(&icon), side);
        let badge = side as f64 * BADGE;
        let every = (side / 64).max(1);
        for y in (0..side).step_by(every) {
            for x in (0..side).step_by(every) {
                let outside = (x as f64) < side as f64 - badge - 1.0 || (y as f64) < side as f64 - badge - 1.0;
                assert!(!outside || near(pixel(&rep, x, y), ORANGE_PIXEL), "{side}: {x},{y}");
            }
        }
        // The badge's middle row, from its left edge: the rim, then the mark's colours.
        let row = side - (badge / 2.0) as usize;
        let at = |share: f64| pixel(&rep, (side as f64 - badge + share * badge) as usize, row);
        let [red, green, blue, _] = at(0.06);
        assert!(side < 128 || (red > 0.8 && green > 0.8 && blue > 0.8), "{side}: the rim is white");
        let [red, green, blue, _] = at(0.16);
        assert!(red < 0.45 && green > 0.3 && blue > 0.45, "{side}: {red} {green} {blue}");
    }
}

#[test]
fn without_a_usable_icon_the_badge_is_on_a_plain_window() {
    let plain = png(&composed(None, 128)).unwrap();
    let whole = orange(64);
    let cut = &whole[..whole.len() / 2];
    let mut garbled = whole.clone();
    let data = garbled.windows(4).position(|name| name == b"IDAT").unwrap();
    garbled[data + 4..data + 12].fill(0xff);
    let large = orange(257);
    for bad in [b"".as_slice(), b"not a picture", cut, &garbled, &large] {
        assert!(png(&composed(Some(bad), 128)).unwrap() == plain, "{} bytes", bad.len());
    }
    assert!(png(&composed(Some(&whole), 128)).unwrap() != plain);
}

#[test]
fn an_icon_that_is_not_square_keeps_its_shape() {
    let all = square(0.0, 0.0, 128.0);
    assert_eq!(fitted(64.0, 64.0, all), all);
    assert_eq!(fitted(64.0, 32.0, all), NSRect::new(NSPoint::new(0.0, 32.0), NSSize::new(128.0, 64.0)));
    assert_eq!(fitted(64.0, 256.0, all), NSRect::new(NSPoint::new(48.0, 0.0), NSSize::new(32.0, 128.0)));
}

#[test]
fn the_image_for_the_dock_has_a_bitmap_for_every_size() {
    let image = of_remote_app(Some(&orange(256)));
    assert_eq!((image.size().width, image.size().height), (POINTS, POINTS));
    let sides: Vec<_> = image.representations().iter().map(|rep| rep.pixelsWide() as usize).collect();
    assert_eq!(sides, PIXELS);
}

#[test]
fn maccontrols_icon_has_the_margin_macos_expects() {
    for side in [16, 32, 128, 1024] {
        let file = of_maccontrol(side).unwrap();
        let rep = NSBitmapImageRep::imageRepWithData(&NSData::with_bytes(&file)).unwrap();
        assert_eq!(rep.pixelsWide() as usize, side);
        assert!(near(pixel(&rep, 0, 0), CLEAR) && near(pixel(&rep, side / 2, 0), CLEAR));
        let [_, _, _, alpha] = pixel(&rep, side / 2, side / 2);
        assert!(alpha > 0.99, "{side}: filled in the middle");
    }
}

/// Whoever changes the drawing has to run `scripts/viewer/make-icon.sh`.
#[test]
fn the_icon_file_of_the_app_is_what_the_code_draws() {
    let file = include_bytes!("../../../../scripts/viewer/MacControl.icns");
    let reps = NSBitmapImageRep::imageRepsWithData(&NSData::with_bytes(file));
    let rep = reps.iter().find(|rep| rep.pixelsWide() == 128).expect("a picture of 128 pixels");
    let rep = rep.downcast::<NSBitmapImageRep>().expect("a bitmap");
    let drawn = bitmap(128, artwork::app).unwrap();
    for y in (0..128).step_by(4) {
        for x in (0..128).step_by(4) {
            let (filed, drawn) = (pixel(&rep, x, y), pixel(&drawn, x, y));
            assert!(near(filed, drawn), "{x},{y}: {filed:?} instead of {drawn:?}");
        }
    }
}
