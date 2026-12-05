// Pure-Rust tracker core: parses the Switch 2 Ocarina of Time remake's GameData
// save container (progress.sav), evaluates the detection rules from save-mapping.json
// against the checklist, and produces the AppState the renderer expects.
// Ported from src/gamedata/{parser,detect,murmur3}.ts and src/core/tracker.ts.
pub mod parser;
pub mod detect;
pub mod murmur3;
pub mod calc;
pub mod state;
pub mod location;
pub mod atlas;

pub use parser::{GameDataFile, parse_game_data};
pub use detect::{evaluate, read_value, evaluate_counter, Rule, CounterRule, State};
