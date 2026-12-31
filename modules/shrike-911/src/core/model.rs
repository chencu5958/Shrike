//! The dispatch model's data types: what a call is, what a unit is doing,
//! and what a scene looks like.

use std::collections::BTreeMap;

/// What happened at a scene. The app reports it and the core turns it into a
/// dispatch: the settings decide whether a unit is sent and the tier decides
/// how far the response escalates.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Incident {
    /// Shots fired: another gunman on the scene.
    Shots,
    /// A fire broke out (one step more intense, up to [`MAX_FIRE`]).
    Fire,
    /// Someone is injured (one more person waiting for a medic).
    Injury,
    /// A bystander called 911.
    Bystander,
    /// The player attacked an officer: the wanted level rises when the
    /// `wanted` switch is on.
    Assault,
    /// The player's car crashed: reported as a bystander call unless the
    /// `exempt` switch is on.
    Crash,
    /// The scene is on water: the coast guard answers instead of patrol.
    Water,
    /// A vehicle is blocking the road: a tow truck is sent.
    Blocked,
    /// The suspects are down: the scene goes quiet and starts resolving.
    Cleared,
}

impl Incident {
    pub fn parse(kind: &str) -> Option<Self> {
        match kind {
            "shots" => Some(Self::Shots),
            "fire" => Some(Self::Fire),
            "injury" => Some(Self::Injury),
            "bystander" => Some(Self::Bystander),
            "assault" => Some(Self::Assault),
            "crash" => Some(Self::Crash),
            "water" => Some(Self::Water),
            "blocked" => Some(Self::Blocked),
            "cleared" => Some(Self::Cleared),
            _ => None,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Status {
    Enroute,
    OnScene,
    Searching,
    Idle,
    /// A medic kneeling beside the injured.
    Treating,
    /// Firefighters fighting the fire (with hoses, or the truck's cannon).
    Fighting,
    /// A tow unit hooking a blocking vehicle.
    Towing,
}

impl Status {
    pub fn name(self) -> &'static str {
        match self {
            Self::Enroute => "enroute",
            Self::OnScene => "onscene",
            Self::Searching => "searching",
            Self::Idle => "idle",
            Self::Treating => "treating",
            Self::Fighting => "fighting",
            Self::Towing => "towing",
        }
    }
}

#[derive(Clone, Debug)]
pub struct Unit {
    pub id: u32,
    pub role: &'static str,
    pub name: String,
    pub status: Status,
    /// Seconds until it reaches the scene (`0` once it is there).
    pub eta: f64,
    /// The ETA it started with: the progress bar is `1 - eta / total`.
    pub total: f64,
    /// Metres to the scene (the app's "240 m").
    pub dist: f64,
    /// The host's entity for this unit (`None` without game access, or when
    /// the spawn failed: the unit then lives in the model only).
    pub entity: Option<u64>,
}

#[derive(Clone, Debug)]
pub struct Scene {
    pub id: &'static str,
    /// The scene the "map waypoint" dispatch button targets.
    pub waypoint: bool,
    /// Response tier 0..=4.
    pub tier: u8,
    /// Suspects still shooting.
    pub shooters: u32,
    /// Seconds the suspects keep fleeing (`> 0` while they do).
    pub evading: f64,
    /// Seconds the scene has been quiet: counts up while nobody shoots, nobody
    /// flees and at least one unit is on scene; the scene resolves at
    /// [`RESOLVE_SECONDS`].
    pub quiet: f64,
    /// The scene is on water: the coast guard answers instead of patrol.
    pub water: bool,
    /// Fire on the scene (`0` none, up to [`MAX_FIRE`]).
    pub fire: u8,
    /// People waiting for a medic.
    pub injured: u32,
    /// Vehicles blocking the road, waiting for a tow.
    pub blocked: u32,
    /// Waypoint assault: units sent there advance with weapons drawn.
    pub assault: bool,
    /// Seconds the medics have worked on the injured.
    pub treat_t: f64,
    /// Seconds the firefighters have worked on the fire.
    pub fire_t: f64,
    /// Seconds the tow unit has worked on the hook.
    pub hook_t: f64,
    /// The director's heat: builds while there is a fight at the scene.
    pub heat: f64,
    /// The director's level (0..=4): how far the pressure has raised the call.
    pub director: u8,
    pub units: Vec<Unit>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CallState {
    Idle,
    Menu,
    Sent,
}

impl CallState {
    pub fn name(self) -> &'static str {
        match self {
            Self::Idle => "idle",
            Self::Menu => "menu",
            Self::Sent => "sent",
        }
    }
}

#[derive(Clone, Debug)]
pub struct Call {
    pub state: CallState,
    /// The service chosen in the menu.
    pub service: Option<&'static str>,
    /// The unit sent for the call (its [`Unit::id`]).
    pub unit: Option<u32>,
}
