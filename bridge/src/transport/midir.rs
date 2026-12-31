use std::sync::{
    Arc, Mutex,
    atomic::{AtomicBool, Ordering},
    mpsc as std_mpsc,
};
use tokio::sync::mpsc::{self, UnboundedReceiver, UnboundedSender};

use super::{MidiFrame, MidiTransport, PortInventory, TransportError, publish};

// Bound incomplete SysEx to prevent an unplugged or malformed device consuming memory.
const MAX_SYSEX: usize = 65_536;

#[derive(Default)]
pub struct SysExReassembler {
    pending: Vec<u8>,
    discarding: bool,
}

impl SysExReassembler {
    pub fn push(&mut self, chunk: &[u8]) -> Vec<MidiFrame> {
        let mut frames = Vec::new();
        let mut ordinary = Vec::new();
        for &byte in chunk {
            if byte >= 0xF8 {
                frames.push(vec![byte]);
            } else if byte == 0xF0 {
                if !ordinary.is_empty() {
                    frames.push(std::mem::take(&mut ordinary));
                }
                self.pending.clear();
                self.discarding = false;
                self.pending.push(byte);
            } else if self.discarding {
                if byte == 0xF7 {
                    self.discarding = false;
                } else if byte >= 0x80 {
                    self.discarding = false;
                    ordinary.push(byte);
                }
            } else if !self.pending.is_empty() {
                if byte == 0xF7 {
                    self.pending.push(byte);
                    frames.push(std::mem::take(&mut self.pending));
                } else if byte < 0x80 && self.pending.len() < MAX_SYSEX - 1 {
                    self.pending.push(byte);
                } else {
                    self.pending.clear();
                    if byte >= 0x80 {
                        ordinary.push(byte);
                    } else {
                        self.discarding = true;
                    }
                }
            } else if byte != 0xF7 {
                ordinary.push(byte);
            }
        }
        if !ordinary.is_empty() {
            frames.push(ordinary);
        }
        frames
    }
}

enum WorkerMessage {
    Connect(
        String,
        String,
        std_mpsc::SyncSender<Result<(), TransportError>>,
    ),
    Disconnect,
    Send(MidiFrame),
}

pub struct MidirAdapter {
    sender: std_mpsc::Sender<WorkerMessage>,
    subscribers: Arc<Mutex<Vec<UnboundedSender<MidiFrame>>>>,
    connected: AtomicBool,
}

impl Default for MidirAdapter {
    fn default() -> Self {
        let (sender, receiver) = std_mpsc::channel();
        let subscribers = Arc::new(Mutex::new(Vec::new()));
        let listeners = Arc::clone(&subscribers);
        std::thread::spawn(move || {
            let mut input = None;
            let mut output: Option<midir::MidiOutputConnection> = None;
            while let Ok(message) = receiver.recv() {
                match message {
                    WorkerMessage::Connect(input_name, output_name, reply) => {
                        input = None;
                        output = None;
                        let result = open_ports(&input_name, &output_name, Arc::clone(&listeners));
                        match result {
                            Ok((new_input, new_output)) => {
                                input = Some(new_input);
                                output = Some(new_output);
                                let _ = reply.send(Ok(()));
                            }
                            Err(error) => {
                                let _ = reply.send(Err(error));
                            }
                        }
                    }
                    WorkerMessage::Disconnect => {
                        input = None;
                        output = None;
                    }
                    WorkerMessage::Send(frame) => {
                        if let Some(connection) = output.as_mut() {
                            if let Err(error) = connection.send(&frame) {
                                eprintln!("MIDI output: {error}");
                            }
                        }
                    }
                }
            }
            drop(input);
        });
        Self {
            sender,
            subscribers,
            connected: AtomicBool::new(false),
        }
    }
}

fn open_ports(
    input_name: &str,
    output_name: &str,
    subscribers: Arc<Mutex<Vec<UnboundedSender<MidiFrame>>>>,
) -> Result<(midir::MidiInputConnection<()>, midir::MidiOutputConnection), TransportError> {
    let mut midi_input =
        midir::MidiInput::new("GigKrew input").map_err(|_| TransportError::Backend)?;
    midi_input.ignore(midir::Ignore::None);
    let midi_output =
        midir::MidiOutput::new("GigKrew output").map_err(|_| TransportError::Backend)?;
    let input_port = midi_input
        .ports()
        .into_iter()
        .find(|port| midi_input.port_name(port).ok().as_deref() == Some(input_name))
        .ok_or(TransportError::UnknownPorts)?;
    let output_port = midi_output
        .ports()
        .into_iter()
        .find(|port| midi_output.port_name(port).ok().as_deref() == Some(output_name))
        .ok_or(TransportError::UnknownPorts)?;
    let output = midi_output
        .connect(&output_port, "GigKrew output")
        .map_err(|_| TransportError::Backend)?;
    let mut reassembler = SysExReassembler::default();
    let input = midi_input
        .connect(
            &input_port,
            "GigKrew input",
            move |_, chunk, _| {
                for frame in reassembler.push(chunk) {
                    publish(&mut subscribers.lock().unwrap(), frame);
                }
            },
            (),
        )
        .map_err(|_| TransportError::Backend)?;
    Ok((input, output))
}

impl MidiTransport for MidirAdapter {
    fn list_ports(&self) -> PortInventory {
        let inputs = midir::MidiInput::new("GigKrew inventory")
            .map(|m| {
                m.ports()
                    .iter()
                    .filter_map(|p| m.port_name(p).ok())
                    .collect()
            })
            .unwrap_or_default();
        let outputs = midir::MidiOutput::new("GigKrew inventory")
            .map(|m| {
                m.ports()
                    .iter()
                    .filter_map(|p| m.port_name(p).ok())
                    .collect()
            })
            .unwrap_or_default();
        PortInventory { inputs, outputs }
    }
    fn connect(&self, input: &str, output: &str) -> Result<(), TransportError> {
        if input.trim().is_empty() || output.trim().is_empty() {
            return Err(TransportError::UnknownPorts);
        }
        if input == output {
            return Err(TransportError::FeedbackLoop);
        }
        self.connected.store(false, Ordering::Release);
        let (sender, receiver) = std_mpsc::sync_channel(1);
        self.sender
            .send(WorkerMessage::Connect(input.into(), output.into(), sender))
            .map_err(|_| TransportError::Backend)?;
        let result = receiver.recv().map_err(|_| TransportError::Backend)?;
        self.connected.store(result.is_ok(), Ordering::Release);
        result
    }
    fn disconnect(&self) {
        self.connected.store(false, Ordering::Release);
        let _ = self.sender.send(WorkerMessage::Disconnect);
    }
    fn send(&self, frame: MidiFrame) -> Result<(), TransportError> {
        if !self.connected.load(Ordering::Acquire) {
            return Err(TransportError::Disconnected);
        }
        self.sender
            .send(WorkerMessage::Send(frame))
            .map_err(|_| TransportError::Disconnected)
    }
    fn subscribe(&self) -> UnboundedReceiver<MidiFrame> {
        let (sender, receiver) = mpsc::unbounded_channel();
        self.subscribers.lock().unwrap().push(sender);
        receiver
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn fragments_realtime_and_truncation() {
        let mut parser = SysExReassembler::default();
        assert!(parser.push(&[0xF0, 1, 2]).is_empty());
        assert_eq!(parser.push(&[0xF8, 3]), vec![vec![0xF8]]);
        assert_eq!(parser.push(&[4, 0xF7]), vec![vec![0xF0, 1, 2, 3, 4, 0xF7]]);
        assert!(parser.push(&[0xF0, 1]).is_empty());
        assert_eq!(parser.push(&[0xF0, 2, 0xF7]), vec![vec![0xF0, 2, 0xF7]]);
        assert!(parser.push(&[0xF0, 3]).is_empty());
        assert_eq!(parser.push(&[0x90, 1, 2]), vec![vec![0x90, 1, 2]]);
        let mut long = vec![0xF0];
        long.extend(vec![1; MAX_SYSEX]);
        assert!(parser.push(&long).is_empty());
        assert!(parser.push(&[1, 2, 0xF7]).is_empty());
        assert_eq!(parser.push(&[0xF0, 7, 0xF7]), vec![vec![0xF0, 7, 0xF7]]);
    }
    #[test]
    fn rejects_empty_and_feedback_loop_without_hardware() {
        let midi = MidirAdapter::default();
        assert_eq!(midi.connect("", "out"), Err(TransportError::UnknownPorts));
        assert_eq!(
            midi.connect("same", "same"),
            Err(TransportError::FeedbackLoop)
        );
    }
}
