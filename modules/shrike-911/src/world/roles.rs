//! What each unit role is made of: the vehicle models it tries (in order),
//! its crew models and their loadouts, and the `KIND_*` order the dispatch
//! core uses.


/// The unit kinds, in the order of [`ROLES`].
pub(super) const KIND_PATROL: u32 = 0;
pub(super) const KIND_SWAT: u32 = 1;
pub(super) const KIND_AIR: u32 = 2;
pub(super) const KIND_EMS: u32 = 3;
pub(super) const KIND_FIRE: u32 = 4;
pub(super) const KIND_K9: u32 = 5;
pub(super) const KIND_TOW: u32 = 6;
pub(super) const KIND_BOAT: u32 = 7;
pub(super) const KIND_TANK: u32 = 8;

/// What the host knows about a unit: on the way, on scene or gone (the
/// values the dispatch core reads from its host).
pub(super) const UNIT_ENROUTE: u8 = 0;
pub(super) const UNIT_ON_SCENE: u8 = 1;
pub(super) const UNIT_LOST: u8 = 2;

/// `WEAPON::_GIVE_WEAPON_COLLECTION_TO_PED`'s reason: `LoadOut`.
pub(super) const REASON_LOADOUT: u32 = 0x0665_32DD;
/// `lo_police_officer`: the police officer loadout (pistol).
pub(super) const LOADOUT_POLICE: u32 = 0xADBC_0C67;
/// The assault rifle item (`_GIVE_ITEM_TO_PED`).
pub(super) const ITEM_RIFLE: u32 = 0xA13B_CF8E;
/// One crew member a role brings.
pub(super) struct Crew {
    /// Ped model (a verified 1.0.2.1 model).
    pub(super) model: &'static str,
    /// `WEAPON::_GIVE_WEAPON_COLLECTION_TO_PED` loadout, `0` for none.
    pub(super) loadout: u32,
    /// One weapon item to give (`_GIVE_ITEM_TO_PED`), `0` for none.
    pub(super) item: u32,
}

/// What a role is made of.
pub(super) struct Role {
    /// Vehicle models to try, in order: a model the game refuses falls
    /// through to the next.
    pub(super) vehicles: &'static [&'static str],
    pub(super) crew: &'static [Crew],
}

pub(super) const POLICE: &str = "s_m_x_vc_policedispatch_00";
pub(super) const SWAT: &str = "s_m_x_aa_armoredswat_00";
pub(super) const EMT: &str = "s_m_x_aa_emt_00";
pub(super) const FIRE: &str = "s_m_x_vd_firefighteruniform_00";
pub(super) const USCG: &str = "s_m_x_aa_coastguardtacticalheavy_00";
pub(super) const PILOT: &str = "s_m_x_aa_navypilot_00";
pub(super) const CIVILIAN: &str = "a_m_y_skater_01";
/// A police dog (Belgian Malinois): the k9 unit's dog.
pub(super) const DOG: &str = "crm_dog_malinoisbelgian_m_00";

/// The role table, in the order of the `KIND_*` constants.
pub(super) static ROLES: [Role; 9] = [
    // patrol: a patrol car with one officer.
    Role {
        vehicles: &["stanierg2", "stanier"],
        crew: &[Crew {
            model: POLICE,
            loadout: LOADOUT_POLICE,
            item: 0,
        }],
    },
    // swat: the riot van, two armoured officers with rifles.
    Role {
        vehicles: &["riot"],
        crew: &[
            Crew {
                model: SWAT,
                loadout: 0,
                item: ITEM_RIFLE,
            },
            Crew {
                model: SWAT,
                loadout: 0,
                item: ITEM_RIFLE,
            },
        ],
    },
    // air: the police helicopter with its pilot.
    Role {
        vehicles: &["polmav"],
        crew: &[Crew {
            model: PILOT,
            loadout: 0,
            item: 0,
        }],
    },
    // ems: the ambulance, two paramedics.
    Role {
        vehicles: &["ambulance", "ambulance2"],
        crew: &[
            Crew {
                model: EMT,
                loadout: 0,
                item: 0,
            },
            Crew {
                model: EMT,
                loadout: 0,
                item: 0,
            },
        ],
    },
    // fire: the pumper, two firefighters.
    Role {
        vehicles: &["firetruk2"],
        crew: &[
            Crew {
                model: FIRE,
                loadout: 0,
                item: 0,
            },
            Crew {
                model: FIRE,
                loadout: 0,
                item: 0,
            },
        ],
    },
    // k9: a patrol car with an officer and the dog.
    Role {
        vehicles: &["stanierg2", "stanier"],
        crew: &[
            Crew {
                model: POLICE,
                loadout: LOADOUT_POLICE,
                item: 0,
            },
            Crew {
                model: DOG,
                loadout: 0,
                item: 0,
            },
        ],
    },
    // tow: the tow truck with its driver.
    Role {
        vehicles: &["towtruck"],
        crew: &[Crew {
            model: CIVILIAN,
            loadout: 0,
            item: 0,
        }],
    },
    // boat: the coast guard boat with a tactical officer.
    Role {
        vehicles: &["coastguard"],
        crew: &[Crew {
            model: USCG,
            loadout: 0,
            item: 0,
        }],
    },
    // tank: the tank with its crew.
    Role {
        vehicles: &["rhino"],
        crew: &[Crew {
            model: POLICE,
            loadout: 0,
            item: 0,
        }],
    },
];

