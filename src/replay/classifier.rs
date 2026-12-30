use std::collections::{HashMap, HashSet};
use std::pin::Pin;
use std::sync::Arc;

use async_compression::tokio::bufread::BrotliDecoder;
use thiserror::Error;
use tokio::io::{AsyncRead, AsyncReadExt, BufReader};
use tokio::sync::Mutex;
use tokio_stream::StreamExt;
use tokio_util::bytes::TryGetError;
use tokio_util::codec::FramedRead;

use crate::ignores::Ignores;
use crate::replay::codec::{ReplayCodec, ReplayFrame};
use crate::replay::pulls::PullTimer;
use crate::util::ErrExt;

#[derive(Error, Debug)]
pub enum ClassifierError {
    #[error("{0}")]
    Io(#[from] std::io::Error),
    #[error("Unrecognized file header {:?}", std::str::from_utf8(.0))]
    UnrecognizedHeader([u8; 4]),
    #[error("Parse error: {0}")]
    ParseError(String),
    #[error("More input expected")]
    EndOfInput,
    #[error("Replay failed the filtering step: {0}")]
    UnwantedReplay(String),
}

impl From<TryGetError> for ClassifierError {
    fn from(_: TryGetError) -> Self {
        Self::EndOfInput
    }
}

bitflags::bitflags! {
    #[derive(Debug, Default, Clone, Copy, PartialEq, Eq, Hash)]
    pub struct ContentFlags: u32 {
        const Unrestricted = 0b00000001;
        const MinLevel     = 0b00000010;
        const SilenceEcho  = 0b00000100;
        const ExplorerMode = 0b00001000;
        const LevelSync    = 0b00010000;
        const Limited      = 0b00100000; // not really sure what this is and we don't need it, included for completeness
    }
}

#[derive(Debug, Default, Clone, Copy)]
pub struct Player {
    pub class: u8,
    pub level: i32,
}

#[derive(Debug, Default, Clone, Copy, PartialEq, Eq, Hash)]
pub struct Enemy {
    pub oid: u32,
    pub nameid: u32,
}

/// director update sent when a duty is completed
const DUTY_COMPLETE: u32 = 0x40000003;

#[derive(Debug, Default, Clone, Copy)]
pub struct Duty {
    pub flags: ContentFlags,
    /// in seconds
    pub longest_pull: i32,
    pub cleared: bool,
}

#[derive(Debug, Default)]
pub struct Classifier {
    pub player: Option<Player>,
    pub zones: HashSet<u16>,
    pub cfcs: HashMap<u16, Duty>,
    pub enemies: HashSet<Enemy>,

    pub eof: bool,

    current_cfc: u16,
}

pub type ErrorChannel = Arc<Mutex<Option<ClassifierError>>>;

impl Classifier {
    pub async fn run<R: AsyncRead + Send + Unpin>(
        mut input: R,
        ignores: &Ignores,
        error: ErrorChannel,
    ) -> Option<Self> {
        match Self::run_impl(&mut input, ignores).await {
            Err(e) => {
                error.lock().await.replace(e);
                None
            }
            Ok(d) => Some(d),
        }
    }

    async fn run_impl<R: AsyncRead + Send + Unpin>(input: &mut R, ignores: &Ignores) -> Result<Self, ClassifierError> {
        let mut input = BufReader::new(input);
        let mut magic = [0u8; 4];

        input.read_exact(&mut magic).await?;

        let mut this = Classifier::default();

        let reader: Pin<Box<dyn AsyncRead + Send>> = match &magic {
            b"BLCB" => Box::pin(BrotliDecoder::new(&mut input)),
            b"BLOG" => Box::pin(&mut input),
            _ => return Err(ClassifierError::UnrecognizedHeader(magic)),
        };

        // the first player actor in a log is often someone else in the party, so remember them all and pick the one the
        // party list puts in slot 0
        let mut players: HashMap<u64, Player> = HashMap::new();
        let mut recorder: Option<u64> = None;
        let mut pulls = PullTimer::default();

        let mut framed = FramedRead::new(reader, ReplayCodec::new());

        // unexpected EOF thrown by FramedRead, not by ReplayCodec, indicates that the replay was truncated in the
        // middle of an op we actually care about (which is pretty rare since we don't care about many of them)
        //
        // the replay should be penalized just in case, since it may be useless depending on where the eof is
        let mut catch_eof = |e: &ClassifierError| {
            if let ClassifierError::Io(i) = e
                && i.kind() == std::io::ErrorKind::UnexpectedEof
            {
                this.eof = true;
                Some(None)
            } else {
                None
            }
        };

        while let Some(frame) = framed.try_next().await.catch(&mut catch_eof)? {
            match frame {
                ReplayFrame::Zone { territory, cfc } => {
                    let longest = pulls.finish();
                    if let Some(duty) = this.cfcs.get_mut(&this.current_cfc) {
                        duty.longest_pull = duty.longest_pull.max(longest);
                    }
                    this.zones.insert(territory);
                    this.current_cfc = cfc;
                    if cfc > 0 {
                        if ignores.cfc.contains(&cfc) {
                            return Err(ClassifierError::UnwantedReplay(format!(
                                "CFC {cfc} is in the ignored list"
                            )));
                        }
                        // a log can visit the same duty more than once, so keep what we know about earlier visits
                        this.cfcs.entry(cfc).or_default().flags = Default::default();
                    }
                }
                ReplayFrame::ContentFlags { flags } => {
                    if this.current_cfc == 0 {
                        warn!("received ContentFlags op ({flags:?}) while cfc = 0");
                        continue;
                    }
                    match flags {
                        Ok(f) => {
                            // we get CFLG 0 at the end of the duty before the zone changes
                            if !f.is_empty() {
                                this.cfcs.entry(this.current_cfc).or_default().flags = f;
                            }
                        }
                        Err(i) => {
                            warn!("received ContentFlags with unknown backing value: {i:X}")
                        }
                    }
                }
                ReplayFrame::ActorCreate { oid, enemy, nameid } => {
                    if enemy && !ignores.oid.contains(&oid) && !ignores.name.contains(&nameid) {
                        this.enemies.insert(Enemy { oid, nameid });
                    }
                }
                ReplayFrame::PlayerCreate { instance, class, level } => {
                    players.entry(instance).or_insert(Player { class, level });
                }
                ReplayFrame::PartySlot { slot, instance } => {
                    pulls.set_party_slot(slot, instance);
                    if slot == 0 && instance != 0 && recorder.is_none() {
                        recorder = Some(instance);
                    }
                }
                ReplayFrame::Version { version, frequency } => {
                    if version < 33 {
                        return Err(ClassifierError::UnwantedReplay(format!(
                            "Replay version {version} is too old and uses insecure anonymization"
                        )));
                    }
                    pulls.set_frequency(frequency);
                }
                ReplayFrame::FrameStart { qpc } => pulls.advance(qpc),
                ReplayFrame::ActorCombat { instance, in_combat } => pulls.set_combat(instance, in_combat),
                ReplayFrame::ActorDestroy { instance } => pulls.set_combat(instance, false),
                ReplayFrame::DirectorUpdate { update } => {
                    if update == DUTY_COMPLETE
                        && let Some(duty) = this.cfcs.get_mut(&this.current_cfc)
                    {
                        duty.cleared = true;
                    }
                }
            }
        }

        let longest = pulls.finish();
        if let Some(duty) = this.cfcs.get_mut(&this.current_cfc) {
            duty.longest_pull = duty.longest_pull.max(longest);
        }

        this.player = recorder.and_then(|i| players.get(&i).copied());

        Ok(this)
    }

    #[instrument]
    pub fn score(flags: ContentFlags) -> i16 {
        if flags.contains(ContentFlags::ExplorerMode) {
            return -100;
        }

        let mut score = 0i16;
        if flags.contains(ContentFlags::Unrestricted) {
            score -= 5;
        }
        if flags.contains(ContentFlags::LevelSync) {
            score += 5;
        }
        if flags.contains(ContentFlags::MinLevel) {
            score += 10;
        }
        if flags.contains(ContentFlags::SilenceEcho) {
            score += 2;
        }
        score
    }

    /// Ranks replays that have the same score, in seconds. A clear counts as 5 extra minutes so that a long enrage wipe
    /// doesn't beat it.
    pub fn pull_time(duty: Duty, has_eof: bool) -> i32 {
        let mut time = duty.longest_pull;
        if duty.cleared {
            time += 300;
        }
        if has_eof {
            time -= 60;
        }
        time
    }

    /// CFCs with their score and pull time, as columns for UNNEST
    pub fn rank_cfcs(&self) -> (Vec<i32>, Vec<i16>, Vec<i32>) {
        self.cfcs
            .iter()
            .map(|(cfc, duty)| (*cfc as i32, Self::score(duty.flags), Self::pull_time(*duty, self.eof)))
            .collect()
    }
}

#[tokio::test]
async fn test_classifier() -> Result<(), Box<dyn std::error::Error>> {
    tracing_subscriber::fmt::init();

    let contents = tokio::fs::File::open("tests/DunScaith_BLM100_2026_12_03_21_21_31.log").await?;

    let klass = Classifier::run(contents, &Default::default(), Default::default())
        .await
        .expect("classifier error");

    info!("{klass:?}");

    // recorded on BLM 100 (job 25), per the file name
    let player = klass.player.expect("no recording player found");
    assert_eq!((player.class, player.level), (25, 100));

    let duty = klass.cfcs.get(&220).expect("Dun Scaith not found");
    assert!(duty.cleared);
    assert_eq!(duty.longest_pull, 526);
    assert_eq!(klass.rank_cfcs(), (vec![220], vec![0], vec![826]));

    Ok(())
}

#[test]
fn test_pull_time() {
    let wipe = Duty {
        longest_pull: 1000,
        ..Default::default()
    };
    let clear = Duty { cleared: true, ..wipe };

    assert_eq!(Classifier::pull_time(wipe, false), 1000);
    assert_eq!(Classifier::pull_time(wipe, true), 940);
    assert_eq!(Classifier::pull_time(clear, false), 1300);
    assert_eq!(Classifier::pull_time(clear, true), 1240);
}
