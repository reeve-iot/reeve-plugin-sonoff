use std::io::BufRead;
use std::process::ExitCode;

use serde_json::Value;
use sonoff_simulator::{Answers, Kind, Options, Simulator};

const USAGE: &str = "\
Plays one Sonoff device on the local network until its input ends.

usage: sonoff-simulator --kind <kind> [--id <id>] [--key <key>] [--port <port>] [--answers <what>] [--no-multicast]

  --kind          switch, diy-switch, strip, power-plug, power-plug-new, dual-relay, dimmer, dimmer-new or climate
  --id            device identifier, 1000abcdef by default
  --key           device key; the device encrypts its messages with it. Without a key it runs in DIY mode
  --port          TCP port of its web server, 8081 by default
  --answers       what a request brings back from a device with a key: 'ack' (default), 'state',
                  'state-to-get-state' for firmware that tells its state only to that request, or 'no-get-state'
                  for firmware that does not know it
  --no-multicast  stay silent on multicast, as if the network did not carry it

A line `name=value` on standard input changes a field of the device and announces it, for example power=\"12.50\".";

fn main() -> ExitCode {
    let options = match parse(std::env::args().skip(1)) {
        Ok(options) => options,
        Err(message) => {
            eprintln!("{message}\n\n{USAGE}");
            return ExitCode::from(2);
        }
    };
    let simulator = match Simulator::start(options) {
        Ok(simulator) => simulator,
        Err(error) => {
            eprintln!("The device cannot start: {error}");
            return ExitCode::FAILURE;
        }
    };
    println!("{}\n{}", simulator.address(), simulator.state());
    for line in std::io::stdin().lock().lines().map_while(Result::ok) {
        if let Some((name, value)) = line.split_once('=') {
            simulator.set(name.trim(), serde_json::from_str(value).unwrap_or_else(|_| Value::from(value)));
        }
        println!("{}", simulator.state());
    }
    ExitCode::SUCCESS
}

fn parse(mut arguments: impl Iterator<Item = String>) -> Result<Options, String> {
    let mut kind = None;
    let mut options = Options {
        kind: Kind::Switch,
        id: "1000abcdef".into(),
        key: None,
        port: 8081,
        multicast: true,
        answers: Answers::Acknowledgement,
    };
    while let Some(argument) = arguments.next() {
        if argument == "--no-multicast" {
            options.multicast = false;
            continue;
        }
        let value = arguments.next().ok_or_else(|| format!("{argument} needs a value."))?;
        match argument.as_str() {
            "--kind" => kind = Kind::ALL.iter().find(|(name, _)| *name == value).map(|(_, kind)| *kind),
            "--id" => options.id = value,
            "--key" => options.key = Some(value),
            "--port" => options.port = value.parse().map_err(|_| format!("'{value}' is not a port."))?,
            "--answers" => {
                options.answers = match value.as_str() {
                    "ack" => Answers::Acknowledgement,
                    "state" => Answers::State,
                    "state-to-get-state" => Answers::StateToGetState,
                    "no-get-state" => Answers::NothingToGetState,
                    _ => return Err(format!("'{value}' is not an answer the device can give.")),
                }
            }
            _ => return Err(format!("Unknown option {argument}.")),
        }
    }
    options.kind = kind.ok_or("Name a device with --kind.")?;
    Ok(options)
}
