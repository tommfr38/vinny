use vinny_plugin::*;

#[derive(Default)]
struct MyPlugin;

impl Plugin for MyPlugin {
    fn about() -> About {
        About::new("My First Plugin", "Writes your message in capitals when it ends with !!")
            .by("Your name")
            .changes_sent_messages()
    }

    fn before_send(&mut self, _vinny: &mut Vinny, text: &str) -> Sending {
        if text.ends_with("!!") {
            Sending::Change(text.to_uppercase())
        } else {
            Sending::AsIs
        }
    }
}

vinny_plugin!(MyPlugin);
