//! Asks the user before something is lost for ever. The program of the
//! assistant shows the question, and the assistant itself cannot answer it.
//!
//! The newer protocol ends the request with the question, and the program sends
//! the request again with the answer. In the older one the question is a
//! request of its own, while the first one waits.

use std::{
    collections::HashMap,
    hash::{BuildHasher as _, Hasher as _, RandomState},
    sync::{Arc, Mutex, PoisonError, mpsc::Sender},
    thread,
    time::{Duration, Instant},
};

use serde_json::{Value, json};

const LONGEST: Duration = Duration::from_secs(600);
const CHECK: Duration = Duration::from_millis(50);
/// The name of the only field, and of the question in the newer protocol.
const FIELD: &str = "confirm";

const NO: &str = "The user said no, so nothing was changed. Do not ask again unless the user \
                  wants it.";
const NO_ANSWER: &str = "The user did not answer, so nothing was changed.";

/// Answers of the user to questions of the older protocol.
#[derive(Clone, Default)]
pub(crate) struct Answers(Arc<Mutex<Arrived>>);

#[derive(Default)]
struct Arrived {
    /// The numbers of questions that still wait, with what came for them.
    waiting: HashMap<String, Option<Value>>,
    /// Nobody can answer any more.
    ended: bool,
}

impl Answers {
    /// Takes a response of the client. Those that nobody waits for are dropped.
    pub fn receive(&self, response: Value) {
        let id = response["id"].as_str().unwrap_or_default();
        if let Some(place) = self.lock().waiting.get_mut(id) {
            *place = Some(response);
        }
    }

    pub fn end(&self) {
        self.lock().ended = true;
    }

    fn lock(&self) -> std::sync::MutexGuard<'_, Arrived> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

pub(crate) struct Question {
    /// What happens, what is lost, and the way back.
    pub message: String,
    /// Stands beside the switch that the user has to turn on.
    pub consent: String,
    /// The answer counts only for a question with the same code.
    pub code: String,
    /// How the user does it without the assistant.
    pub by_hand: String,
}

impl Question {
    fn params(&self) -> Value {
        json!({
            "message": self.message,
            "requestedSchema": {
                "type": "object",
                "properties": {
                    FIELD: { "type": "boolean", "title": self.consent, "default": false },
                },
                "required": [FIELD],
            },
        })
    }
}

/// How the program of the assistant can ask the user.
#[derive(Clone, Copy, Default, PartialEq)]
enum Way {
    #[default]
    None,
    /// With a request of the server.
    Request,
    /// With the result of the request that needs it.
    Result,
}

struct Asked {
    code: String,
    since: Instant,
}

pub(crate) struct User {
    way: Way,
    outgoing: Sender<Value>,
    answers: Answers,
    number: u32,
    /// Questions of the newer protocol, by their state.
    asked: HashMap<String, Asked>,
    /// What came back with the present request: its state and the answer.
    answered: Option<(String, Value)>,
    /// The result with a question, in place of the one of the tool.
    unanswered: Option<Value>,
}

impl User {
    pub fn new(outgoing: Sender<Value>, answers: Answers) -> Self {
        Self {
            way: Way::None,
            outgoing,
            answers,
            number: 0,
            asked: HashMap::new(),
            answered: None,
            unanswered: None,
        }
    }

    /// The older protocol tells it once.
    pub fn begins(&mut self, capabilities: &Value) {
        self.way = way(capabilities, Way::Request);
    }

    /// The newer one tells it with each request.
    pub fn asks(&mut self, capabilities: &Value, params: &Value) {
        self.way = way(capabilities, Way::Result);
        self.answered = params["requestState"].as_str().map(|state| {
            let answer = params["inputResponses"][FIELD].clone();
            (state.to_owned(), answer)
        });
    }

    pub fn take_unanswered(&mut self) -> Option<Value> {
        self.unanswered.take()
    }

    /// `Ok` only if the user has said yes to this question.
    pub fn confirms(
        &mut self,
        question: &Question,
        is_cancelled: impl Fn() -> bool,
    ) -> Result<(), String> {
        match self.way {
            Way::None => Err(format!(
                "Nothing was changed. Only the user may decide this, and your program cannot \
                 show them a question of Blinkwright. Tell them what is lost, and that they can \
                 do it themselves: {} Do not do it for them.\n\n{}",
                question.by_hand, question.message
            )),
            Way::Request => self.wait_for(question, is_cancelled),
            Way::Result => self.look_for(question),
        }
    }

    fn wait_for(
        &mut self,
        question: &Question,
        is_cancelled: impl Fn() -> bool,
    ) -> Result<(), String> {
        self.number += 1;
        // The numbers of the client are its own, so these have another form.
        let id = format!("question-{}", self.number);
        self.answers.lock().waiting.insert(id.clone(), None);
        let request = json!({ "jsonrpc": "2.0", "id": id, "method": "elicitation/create",
            "params": question.params() });
        self.outgoing.send(request).map_err(|_| NO_ANSWER)?;
        let end = Instant::now() + LONGEST;
        let answer = loop {
            let mut arrived = self.answers.lock();
            let is_there = arrived.waiting.get(&id).is_some_and(Option::is_some);
            if is_there || arrived.ended || is_cancelled() || Instant::now() >= end {
                break arrived.waiting.remove(&id).flatten();
            }
            drop(arrived);
            thread::sleep(CHECK);
        };
        judge(&answer.ok_or(NO_ANSWER)?["result"])
    }

    fn look_for(&mut self, question: &Question) -> Result<(), String> {
        self.asked
            .retain(|_, asked| asked.since.elapsed() < LONGEST);
        if let Some((state, answer)) = self.answered.take()
            // Taken away, so that one yes never counts twice.
            && let Some(asked) = self.asked.remove(&state)
            && asked.code == question.code
        {
            return judge(&answer);
        }
        let state = format!("{:016x}{:016x}", random(), random());
        let asked = Asked {
            code: question.code.clone(),
            since: Instant::now(),
        };
        self.asked.insert(state.clone(), asked);
        self.unanswered = Some(json!({
            "resultType": "input_required",
            "inputRequests": {
                FIELD: { "method": "elicitation/create", "params": question.params() },
            },
            "requestState": state,
        }));
        Err(NO_ANSWER.into())
    }
}

fn way(capabilities: &Value, way: Way) -> Way {
    let Some(kinds) = capabilities["elicitation"].as_object() else {
        return Way::None;
    };
    // An empty one means a form. Some programs can only open a website.
    match kinds.is_empty() || kinds.contains_key("form") {
        true => way,
        false => Way::None,
    }
}

fn judge(answer: &Value) -> Result<(), String> {
    match answer["action"].as_str() {
        Some("accept") if answer["content"][FIELD] == true => Ok(()),
        Some("accept" | "decline") => Err(NO.into()),
        _ => Err(NO_ANSWER.into()),
    }
}

/// The standard library begins each of these with random numbers of the system.
fn random() -> u64 {
    RandomState::new().build_hasher().finish()
}

#[cfg(test)]
mod tests {
    use std::sync::mpsc::{Receiver, channel};

    use super::*;

    fn question(code: &str) -> Question {
        Question {
            message: "All is lost".into(),
            consent: "Erase".into(),
            code: code.into(),
            by_hand: "In the window.".into(),
        }
    }

    fn user() -> (User, Receiver<Value>, Answers) {
        let (sender, receiver) = channel();
        let answers = Answers::default();
        (User::new(sender, answers.clone()), receiver, answers)
    }

    #[test]
    fn nothing_happens_if_the_user_cannot_be_asked() {
        let (mut user, sent, _) = user();
        for capabilities in [json!({}), json!({ "elicitation": { "url": {} } })] {
            user.begins(&capabilities);
            let why = user.confirms(&question("a"), || false).unwrap_err();
            assert!(why.contains("In the window."), "{why}");
        }
        assert!(sent.try_recv().is_err());
    }

    #[test]
    fn only_a_clear_yes_counts() {
        let yes = json!({ "action": "accept", "content": { "confirm": true } });
        assert!(judge(&yes).is_ok());
        for no in [
            json!({ "action": "accept", "content": { "confirm": false } }),
            json!({ "action": "accept", "content": { "confirm": "true" } }),
            json!({ "action": "accept" }),
            json!({ "action": "decline", "content": { "confirm": true } }),
            json!({ "action": "cancel" }),
            Value::Null,
        ] {
            assert!(judge(&no).is_err(), "{no}");
        }
    }

    #[test]
    fn waits_for_the_answer_in_the_older_protocol() {
        let (mut user, sent, answers) = user();
        user.begins(&json!({ "elicitation": {} }));
        let program = thread::spawn(move || {
            let asked = sent.recv().unwrap();
            assert_eq!(asked["method"], "elicitation/create");
            assert_eq!(asked["params"]["message"], "All is lost");
            let yes = json!({ "action": "accept", "content": { "confirm": true } });
            answers.receive(json!({ "id": "question-9", "result": yes }));
            answers.receive(json!({ "id": asked["id"], "result": yes }));
            // The next one ends with the program.
            sent.recv().unwrap();
            answers.end();
        });
        user.confirms(&question("a"), || false).unwrap();
        let why = user.confirms(&question("a"), || false).unwrap_err();
        assert_eq!(why, NO_ANSWER);
        program.join().unwrap();
        assert!(user.confirms(&question("a"), || true).is_err());
    }

    #[test]
    fn an_answer_counts_once_and_only_for_its_question() {
        let (mut user, ..) = user();
        let form = json!({ "elicitation": { "form": {} } });
        let answer = |state: &Value| {
            let yes = json!({ "action": "accept", "content": { "confirm": true } });
            json!({ "requestState": state, "inputResponses": { "confirm": yes } })
        };
        let mut ask = |code: &str, params: &Value| {
            user.asks(&form, params);
            let result = user.confirms(&question(code), || false);
            let next = user.take_unanswered();
            (
                result.is_ok(),
                next.map(|next| next["requestState"].clone()),
            )
        };
        let (_, state) = ask("a", &json!({}));
        let state = answer(&state.unwrap());
        assert_eq!(ask("a", &state), (true, None));
        assert!(!ask("a", &state).0, "the same yes again");

        let (_, state) = ask("a", &json!({}));
        assert!(!ask("b", &answer(&state.unwrap())).0, "another question");
        assert!(!ask("a", &answer(&json!("invented"))).0);
    }
}
