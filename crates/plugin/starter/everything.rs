//! Uses everything a plugin can do. For Vinny's tests.
use vinny_plugin::*;

#[derive(Default)]
struct Everything { seen: u32 }

impl Plugin for Everything {
    fn about() -> About {
        About::new("Everything", "Tries all a plugin can do")
            .by("A test")
            .version("1.0")
            .changes_sent_messages()
            .reads_new_messages()
            .command("roll-dice", "Rolls a dice only you see")
            .command("bold", "Sends your text in bold")
            .message_button("Count words")
    }

    fn started(&mut self, vinny: &mut Vinny) {
        self.seen = vinny.load("seen").and_then(|n| n.parse().ok()).unwrap_or(0);
    }

    fn before_send(&mut self, _vinny: &mut Vinny, text: &str) -> Sending {
        match text {
            "crash" => panic!("on purpose"),
            "secret" => Sending::Stop("That stays secret.".into()),
            _ => Sending::Change(text.replace(":)", "🙂")),
        }
    }

    fn on_message(&mut self, vinny: &mut Vinny, message: &Message) {
        self.seen += 1;
        vinny.save("seen", &self.seen.to_string());
        if message.text == "toast please" {
            vinny.toast(&format!("{} asked for a toast. Seen: {}", message.author, self.seen));
        }
    }

    fn on_command(&mut self, vinny: &mut Vinny, name: &str, text: &str) -> Answer {
        match name {
            "bold" => Answer::Send(format!("**{text}**")),
            _ => Answer::OnlyMe(format!("You rolled {}", vinny.random(text.parse().unwrap_or(6)))),
        }
    }

    fn on_button(&mut self, vinny: &mut Vinny, _label: &str, message: &Message) {
        let words = format!("{} words", message.text.split_whitespace().count());
        vinny.copy(&words);
        vinny.toast(&words);
    }
}

vinny_plugin!(Everything);
