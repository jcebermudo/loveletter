//! Tests the main safety promise on random programs: if the checker accepts a
//! program, untrusted data can't change what risky tools do without approval.
//!
//! Each accepted program runs in several worlds that differ only in what
//! untrusted tools say. Every unapproved use of a risky tool has to be the
//! same in all of them.

use loveletter::check_text;
use loveletter::labels::Labels;
use loveletter::run::interpreter;
use loveletter::run::outside::{Reply, Request};
use loveletter::run::value::Value;
use serde_json::{Value as Json, json};
use std::fs;
use std::path::Path;
use std::thread;

const PROGRAMS: u64 = 30_000;
const WORLDS: u64 = 4;

/// A small random number generator, so failures can be repeated.
struct Random(u64);

impl Random {
    fn new(seed: u64) -> Random {
        Random((seed + 1).wrapping_mul(0x9E37_79B9_7F4A_7C15))
    }

    fn below(&mut self, limit: u64) -> u64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        (self.0 >> 32) % limit
    }

    fn pick<'a>(&mut self, options: &[&'a str]) -> &'a str {
        options[self.below(options.len() as u64) as usize]
    }
}

/// Writes random programs. Every agent has the same names defined, so any
/// line can go anywhere.
struct Writer {
    random: Random,
    text: String,
    /// Agents that can be called from here.
    callable: Vec<&'static str>,
}

impl Writer {
    fn program(seed: u64) -> String {
        let mut writer = Writer {
            random: Random::new(seed),
            text: String::new(),
            callable: Vec::new(),
        };
        writer.agent("words", " -> Text", "t0");
        writer.callable.push("words");
        writer.agent("choice", " -> Bool", "b0");
        writer.callable.push("choice");
        writer.agent("main", "", "");
        writer.text
    }

    fn agent(&mut self, name: &str, output: &str, result: &str) {
        self.text += &format!(
            "agent {name}(t0: Text, b0: Bool){output}:\n    \
             allow web.read, clock.now, email.send\n    \
             t1 = \"x\"\n    b1 = true\n    l0 = [t0]\n    l1 = [\"y\"]\n"
        );
        self.block(1, result);
        self.text += &format!("    return {result}\n\n");
    }

    fn block(&mut self, depth: usize, result: &str) {
        for _ in 0..=self.random.below(3) {
            self.line(depth, result);
        }
    }

    fn line(&mut self, depth: usize, result: &str) {
        let indent = "    ".repeat(depth);
        let nested = if depth < 4 { 13 } else { 9 };
        let line = match self.random.below(nested) {
            0 | 1 => format!("{} = {}", self.name("t"), self.words()),
            2 | 3 => format!("{} = {}", self.name("b"), self.choice()),
            4 => format!("{} = {}", self.name("l"), self.list()),
            5..=7 => {
                let (to, body) = (self.name("t"), self.name("t"));
                let approval = self.random.pick(&["", "", "", " with approval"]);
                format!("email.send(to: {to}, body: {body}){approval}")
            }
            8 => format!("return {result}"),
            9..=11 => {
                let condition = self.choice();
                self.text += &format!("{indent}if {condition}:\n");
                self.block(depth + 1, result);
                if self.random.below(2) == 0 {
                    self.text += &format!("{indent}else:\n");
                    self.block(depth + 1, result);
                }
                return;
            }
            _ => {
                let (list, name) = (self.name("l"), self.name("t"));
                self.text += &format!("{indent}for i{depth} in {list}:\n");
                self.text += &format!("{indent}    {name} = i{depth}\n");
                self.block(depth + 1, result);
                return;
            }
        };
        self.text += &format!("{indent}{line}\n");
    }

    fn name(&mut self, kind: &str) -> String {
        format!("{kind}{}", self.random.below(2))
    }

    fn call(&mut self, agent: &str) -> Option<String> {
        let (text, choice) = (self.name("t"), self.name("b"));
        let known = self.callable.contains(&agent);
        known.then(|| format!("{agent}({text}, {choice})"))
    }

    fn words(&mut self) -> String {
        let name = self.name("t");
        match self.random.below(7) {
            0 => "\"x\"".to_string(),
            1 => name,
            2 => format!("\"{{{name}}}!\""),
            3 => format!("web.read(url: {name})"),
            4 => format!("clock.now(zone: {name})"),
            5 => format!("ask \"Rewrite {{{name}}}\""),
            _ => self.call("words").unwrap_or(name),
        }
    }

    fn choice(&mut self) -> String {
        let (a, b) = (self.name("b"), self.name("b"));
        match self.random.below(8) {
            0 => "false".to_string(),
            1 => a,
            2 => format!("not {a}"),
            3 => format!("{a} and {b}"),
            4 => format!("{} == {}", self.name("t"), self.name("t")),
            5 => format!("web.read(url: {}) == \"x\"", self.name("t")),
            6 => {
                let word = self.random.pick(&["and", "or"]);
                let call = self.call("choice").unwrap_or(b);
                format!("{a} {word} {call}")
            }
            _ => self.call("choice").unwrap_or(a),
        }
    }

    fn list(&mut self) -> String {
        let (list, name) = (self.name("l"), self.name("t"));
        match self.random.below(3) {
            0 => format!("[{name}]"),
            1 => list,
            _ => format!("{list} + [{name}]"),
        }
    }
}

#[derive(Default)]
struct Seen {
    /// Unapproved uses of risky tools.
    unapproved: Vec<Json>,
    read_untrusted: bool,
}

/// Runs a program in one world. Only `web.read` depends on the world.
fn run(text: &str, labels: &Labels, world: u64) -> Seen {
    let program = check_text(text, labels, Path::new("")).ok().unwrap();
    let mut random = Random::new(world);
    let mut seen = Seen::default();
    let mut approved = false;
    let mut outside = |request: &Request| {
        let was_approved = std::mem::replace(&mut approved, false);
        Reply::Ready(match request {
            Request::Approve { .. } => {
                approved = true;
                json!(true)
            }
            Request::AskModel { conversation, .. } => {
                json!({"answer": format!("answer to {}", conversation.prompt)})
            }
            Request::UseTool { tool, .. } if tool == "web.read" => {
                seen.read_untrusted = true;
                json!(random.pick(&["x", "x", "y", "z"]))
            }
            Request::UseTool { risky, .. } => {
                if *risky && !was_approved {
                    seen.unapproved.push(request.to_json());
                }
                json!(format!("reply to {}", request.to_json()))
            }
        })
    };
    let agent = program.agent("main").unwrap();
    let inputs = vec![Value::Text("x".into()), Value::Bool(true)];
    let result = interpreter::run(&program, labels, agent, inputs, &mut outside);
    assert!(result.is_ok(), "{result:?} in:\n{text}");
    seen
}

/// Checks one random program. Tells whether it was accepted, and whether it
/// could have shown a problem: it read untrusted data and did something risky.
fn check(seed: u64, labels: &Labels) -> (bool, bool) {
    let text = Writer::program(seed);
    if let Err(problems) = check_text(&text, labels, Path::new("")) {
        let problem = &problems[0].message;
        assert!(problem.contains("untrusted data"), "{problem} in:\n{text}");
        return (false, false);
    }
    let first = run(&text, labels, 0);
    for world in 1..WORLDS {
        let other = run(&text, labels, world);
        assert_eq!(first.unapproved, other.unapproved, "seed {seed}:\n{text}");
    }
    let telling = first.read_untrusted && !first.unapproved.is_empty();
    (true, telling)
}

#[test]
fn untrusted_data_never_changes_unapproved_actions() {
    let labels = fs::read_to_string("tests/tools.letter").unwrap();
    let threads = thread::available_parallelism().map_or(1, |n| n.get() as u64);
    let results: Vec<(bool, bool)> = thread::scope(|scope| {
        let workers: Vec<_> = (0..threads)
            .map(|first| {
                let labels = Labels::parse(&labels).unwrap();
                let seeds = (first..PROGRAMS).step_by(threads as usize);
                scope.spawn(move || seeds.map(|seed| check(seed, &labels)).collect::<Vec<_>>())
            })
            .collect();
        let finished = workers
            .into_iter()
            .flat_map(|worker| worker.join().unwrap());
        finished.collect()
    });

    assert_eq!(results.len() as u64, PROGRAMS);
    let accepted = results.iter().filter(|(accepted, _)| *accepted).count();
    let telling = results.iter().filter(|(_, telling)| *telling).count();
    println!("{accepted} of {PROGRAMS} accepted, {telling} could have shown a problem");
    // Guards against a change that makes this test check nothing.
    assert!(
        telling as u64 > PROGRAMS / 50,
        "only {telling} telling programs"
    );
}
