//! The LED: the product's mark and its run state indicator.

use gpui_kit::*;

pub fn led(diameter: f32, color: Hsla, lit: bool) -> Div {
    let led = div().flex_none().size(px(diameter)).rounded_full();
    if !lit {
        return led.bg(color.opacity(0.16));
    }
    let glow = BoxShadow::new(px(0.), px(0.), color.opacity(0.55)).blur_radius(px(diameter));
    led.bg(color).shadow(vec![glow])
}
