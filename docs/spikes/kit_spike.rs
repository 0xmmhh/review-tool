use gpui::*;
use gpui_component::{Root, input::{Input, InputState}};

struct Demo { input: Entity<InputState> }

impl Render for Demo {
    fn render(&mut self, _w: &mut Window, _cx: &mut Context<Self>) -> impl IntoElement {
        div().size_full().p_4().bg(rgb(0x202227)).child(Input::new(&self.input))
    }
}

fn main() {
    let app = Application::with_platform(gpui_platform::current_platform(false));
    app.run(|cx: &mut App| {
        gpui_component::init(cx);
        cx.spawn(async move |cx| {
            cx.open_window(WindowOptions::default(), |window, cx| {
                let input = cx.new(|cx| InputState::new(window, cx).placeholder("Comment…"));
                let view = cx.new(|_| Demo { input });
                cx.new(|cx| Root::new(view, window, cx))
            })?;
            Ok::<_, anyhow::Error>(())
        }).detach();
    });
}
