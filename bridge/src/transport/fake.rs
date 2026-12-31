use std::sync::Mutex;
use tokio::sync::mpsc::{self, UnboundedReceiver, UnboundedSender};

use super::{MidiFrame, MidiTransport, PortInventory, TransportError, publish};

const INPUT: &str = "Fake MIDI input";
const OUTPUT: &str = "Fake MIDI output";

struct State {
    connected: bool,
    sent: Vec<MidiFrame>,
    subscribers: Vec<UnboundedSender<MidiFrame>>,
}

pub struct FakeMidiTransport(Mutex<State>);

impl Default for FakeMidiTransport {
    fn default() -> Self {
        Self(Mutex::new(State {
            connected: true,
            sent: Vec::new(),
            subscribers: Vec::new(),
        }))
    }
}

impl FakeMidiTransport {
    pub fn inject(&self, frame: MidiFrame) {
        let mut state = self.0.lock().unwrap();
        if state.connected {
            publish(&mut state.subscribers, frame);
        }
    }

    pub fn take_sent(&self) -> Vec<MidiFrame> {
        std::mem::take(&mut self.0.lock().unwrap().sent)
    }
}

impl MidiTransport for FakeMidiTransport {
    fn list_ports(&self) -> PortInventory {
        PortInventory {
            inputs: vec![INPUT.into()],
            outputs: vec![OUTPUT.into()],
        }
    }

    fn connect(&self, input_name: &str, output_name: &str) -> Result<(), TransportError> {
        if (input_name, output_name) != (INPUT, OUTPUT) {
            return Err(TransportError::UnknownPorts);
        }
        self.0.lock().unwrap().connected = true;
        Ok(())
    }

    fn disconnect(&self) {
        self.0.lock().unwrap().connected = false;
    }

    fn send(&self, frame: MidiFrame) -> Result<(), TransportError> {
        let mut state = self.0.lock().unwrap();
        if !state.connected {
            return Err(TransportError::Disconnected);
        }
        state.sent.push(frame);
        Ok(())
    }

    fn subscribe(&self) -> UnboundedReceiver<MidiFrame> {
        let (sender, receiver) = mpsc::unbounded_channel();
        self.0.lock().unwrap().subscribers.push(sender);
        receiver
    }
}
