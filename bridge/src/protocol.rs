use serde::{Deserialize, Serialize};

pub const STRIP_COUNT: usize = 8;
pub const MASTER_FADER: u8 = STRIP_COUNT as u8;
pub const FADER_MAX: u16 = 16_383;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "v")]
pub enum Wire<T> {
    #[serde(rename = "v1")]
    V1(T),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum BridgeMode {
    Demo,
    Live,
    Reaper,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum ButtonId {
    Rec { strip: u8 },
    Solo { strip: u8 },
    Mute { strip: u8 },
    Select { strip: u8 },
    AssignTrack,
    AssignSend,
    AssignPan,
    AssignPlugin,
    AssignEq,
    AssignInstrument,
    Flip,
    Modifier { modifier: Modifier },
    FunctionKey { index: u8 },
    BankLeft,
    BankRight,
    ChannelLeft,
    ChannelRight,
    Rewind,
    FastForward,
    Stop,
    Play,
    Record,
    MarkerMode,
    MarkerPrev,
    MarkerNext,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Modifier {
    Shift,
    Option,
    Control,
    Alt,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum ModifiedAction {
    Button { button: ButtonId },
    VpotPress { strip: u8 },
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum RigCommand {
    Reaper {
        action: ReaperAction,
    },
    FaderTouch {
        fader: u8,
        touched: bool,
    },
    FaderMove {
        fader: u8,
        position: u16,
    },
    Button {
        button: ButtonId,
    },
    SelectPress {
        strip: u8,
        pressed: bool,
    },
    SendSelect {
        slot: u8,
    },
    Modified {
        modifier: Modifier,
        action: ModifiedAction,
    },
    VpotTurn {
        strip: u8,
        delta: i8,
    },
    VpotPress {
        strip: u8,
    },
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum ServerEvent {
    ReaperSnapshot {
        snapshot: ReaperSnapshot,
    },
    Snapshot {
        snapshot: Box<MixerSnapshot>,
    },
    Meters {
        meters: [MeterSnapshot; STRIP_COUNT],
    },
    Error {
        message: String,
    },
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum ReaperAction {
    SetVolume {
        track: u32,
        volume_norm: f32,
        touch_end: bool,
    },
    SetPan {
        track: u32,
        pan: f32,
        touch_end: bool,
    },
    ToggleMute {
        track: u32,
    },
    ToggleSolo {
        track: u32,
    },
    ToggleRecArm {
        track: u32,
    },
    SelectTrack {
        track: u32,
    },
    Transport {
        command: ReaperTransportCommand,
    },
    JumpMarker {
        id: u32,
    },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ReaperTransportCommand {
    Play,
    Stop,
    Record,
    Repeat,
    Rewind,
    FastForward,
    PrevMarker,
    NextMarker,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct ReaperTrackSnapshot {
    pub index: u32,
    pub name: String,
    pub color: Option<String>,
    pub folder_depth: u8,
    pub is_folder: bool,
    pub parent_index: Option<u32>,
    #[serde(default)]
    pub spacer_before: bool,
    pub volume_norm: f32,
    pub db_tenths: Option<i16>,
    pub pan: f32,
    pub mute: bool,
    pub solo: bool,
    pub rec_arm: bool,
    pub selected: bool,
    pub has_fx: bool,
    pub send_count: u32,
    pub meter_peak: u8,
    pub meter_clip: bool,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct ReaperMasterSnapshot {
    pub volume_norm: f32,
    pub db_tenths: Option<i16>,
    pub pan: f32,
    pub mute: bool,
    pub meter_peak: u8,
    pub meter_clip: bool,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct ReaperTransportSnapshot {
    pub playing: bool,
    pub paused: bool,
    pub recording: bool,
    pub repeat: bool,
    pub position_str: String,
    pub beats_str: String,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct ReaperMarkerSnapshot {
    pub id: u32,
    pub name: String,
    pub position: f64,
    pub color: Option<String>,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct ReaperSnapshot {
    pub connected: bool,
    pub url: String,
    pub fx_bridge_ready: bool,
    #[serde(default)]
    pub fx_bridge_version: u8,
    pub master: ReaperMasterSnapshot,
    pub tracks: Vec<ReaperTrackSnapshot>,
    pub transport: ReaperTransportSnapshot,
    pub markers: Vec<ReaperMarkerSnapshot>,
}

impl ReaperSnapshot {
    pub(crate) fn set_fx_bridge_version(&mut self, version: u8) {
        self.fx_bridge_version = version;
        self.fx_bridge_ready = version >= 1;
    }
}

#[derive(Debug, Serialize, Deserialize)]
pub struct ReaperRouting {
    pub master_send: bool,
    pub sends: Vec<ReaperRoutingSend>,
    pub hw_outputs: Vec<ReaperHardwareOutput>,
}

#[derive(Debug, Serialize, Deserialize)]
pub struct ReaperRouteControls {
    pub index: u32,
    pub volume_norm: f32,
    pub db_tenths: Option<i16>,
    pub pan: f32,
    pub mute: bool,
    pub mode: u8,
}

#[derive(Debug, Serialize, Deserialize)]
pub struct ReaperRoutingSend {
    #[serde(flatten)]
    pub controls: ReaperRouteControls,
    pub dest_track: u32,
    pub dest_name: String,
}

#[derive(Debug, Serialize, Deserialize)]
pub struct ReaperHardwareOutput {
    #[serde(flatten)]
    pub controls: ReaperRouteControls,
    #[serde(flatten)]
    pub output: ReaperHardwareOutputChoice,
}

#[derive(Debug, Serialize, Deserialize)]
pub struct ReaperHardwareOutputChoice {
    pub dst_chan: u32,
    pub stereo: bool,
    pub label: String,
}

#[derive(Debug, Serialize, Deserialize)]
pub struct ReaperFxGainReduction {
    pub gr_db: Option<f32>,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct ReaperSendSnapshot {
    pub index: u32,
    pub target_track: i32,
    pub target_name: String,
    pub volume_norm: f32,
    pub db_tenths: Option<i16>,
    pub pan: f32,
    pub mute: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct MixerSnapshot {
    pub mode: BridgeMode,
    pub strips: [StripSnapshot; STRIP_COUNT],
    pub master: FaderSnapshot,
    pub navigation: NavigationSnapshot,
    pub transport: TransportSnapshot,
    pub timecode: String,
    pub assignment: String,
    pub assign_mode: AssignModeSnapshot,
    pub flip: LedState,
    pub modifiers: ModifierSnapshot,
    pub function_keys: [LedState; 4],
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct StripSnapshot {
    pub scribble_top: String,
    pub scribble_bottom: String,
    pub fader: FaderSnapshot,
    pub meter: MeterSnapshot,
    pub vpot: VpotSnapshot,
    pub rec: LedState,
    pub solo: LedState,
    pub mute: LedState,
    pub select: LedState,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct MeterSnapshot {
    pub peak: u8,
    pub clip: bool,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct VpotSnapshot {
    pub mode: VpotRingMode,
    pub value: u8,
    pub center_led: bool,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum VpotRingMode {
    #[default]
    Single,
    BoostCut,
    Wrap,
    Spread,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct FaderSnapshot {
    pub position: u16,
    pub db_tenths: Option<i16>,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct NavigationSnapshot {
    pub bank_left: LedState,
    pub bank_right: LedState,
    pub channel_left: LedState,
    pub channel_right: LedState,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct TransportSnapshot {
    pub rewind: LedState,
    pub fast_forward: LedState,
    pub stop: LedState,
    pub play: LedState,
    pub record: LedState,
    pub marker_mode: LedState,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct AssignModeSnapshot {
    pub track: LedState,
    pub send: LedState,
    pub pan: LedState,
    pub plugin: LedState,
    pub eq: LedState,
    pub instrument: LedState,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct ModifierSnapshot {
    pub shift: LedState,
    pub option: LedState,
    pub control: LedState,
    pub alt: LedState,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum LedState {
    #[default]
    Off,
    Flash,
    On,
}
