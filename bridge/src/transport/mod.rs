pub mod demo;
pub mod fake;

use std::{error::Error, fmt};
use tokio::sync::mpsc::{UnboundedReceiver, UnboundedSender};

pub type MidiFrame = Vec<u8>;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PortInventory {
    pub inputs: Vec<String>,
    pub outputs: Vec<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TransportError {
    UnknownPorts,
    Disconnected,
}

impl fmt::Display for TransportError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::UnknownPorts => "Choose a valid MIDI input and a separate output",
            Self::Disconnected => "MIDI transport is disconnected",
        })
    }
}

impl Error for TransportError {}

pub trait MidiTransport: Send + Sync {
    fn list_ports(&self) -> PortInventory;
    fn connect(&self, input_name: &str, output_name: &str) -> Result<(), TransportError>;
    fn disconnect(&self);
    fn send(&self, frame: MidiFrame) -> Result<(), TransportError>;
    fn subscribe(&self) -> UnboundedReceiver<MidiFrame>;
}

fn publish(subscribers: &mut Vec<UnboundedSender<MidiFrame>>, frame: MidiFrame) {
    subscribers.retain(|subscriber| subscriber.send(frame.clone()).is_ok());
}
