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

use crate::replay::codec::{ReplayCodec, ReplayFrame};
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

#[derive(Debug, Default)]
pub struct Classifier {
    pub player: Option<Player>,
    pub zones: HashSet<u16>,
    pub cfcs: HashMap<u16, ContentFlags>,
    pub enemies: HashSet<(u32, u32)>,

    pub eof: bool,

    current_cfc: u16,
}

pub type ErrorChannel = Arc<Mutex<Option<ClassifierError>>>;

const GENERIC_HELPER: u32 = 0x233C;

fn ignored_cfcs() -> HashSet<u16> {
    let mut hs = HashSet::default();

    // pvp
    hs.extend([
        127, 130, 180, 277, 599, 701, 835, 836, 837, 838, 839, 840, 841, 842, 843, 847, 848, 849, 850, 851, 852, 853,
        854, 855, 856, 857, 858, 859, 860, 861, 862, 863, 864, 887, 888, 889, 890, 891, 892, 893, 894, 895, 912, 913,
        914, 915, 916, 917, 918, 919, 920, 921, 922, 923, 967, 968, 969, 970, 971, 972, 973, 974, 975, 976, 977, 978,
        1046, 1047, 1048, 1049, 1050, 1051, 1052, 1053, 1054, 1055, 1056, 1057, 1080, 1102, 1103, 1104, 1105, 1106,
        1107, 1108, 1109, 1110, 1111, 1112, 1113,
    ]);

    // gold saucer
    hs.extend([
        195, 197, 198, 199, 481, 482, 483, 484, 485, 486, 487, 488, 489, 490, 491, 492, 493, 494, 495, 496, 497, 498,
        499, 500, 501, 502, 503, 504, 505, 506, 507, 508, 509, 510, 511, 512, 513, 514, 515, 516, 517, 518, 519, 520,
        521, 522, 523, 524, 525, 526, 527, 528, 529, 530, 531, 532, 533, 534, 535, 552, 553, 554, 555, 556, 557, 558,
        559, 560, 561, 562, 563, 564, 565, 566, 567, 568, 569, 570, 571, 572, 573, 574, 575, 576, 577, 578, 579, 600,
        601, 602, 603, 604, 605, 606, 607, 608, 640, 641, 642, 643, 644, 645, 650, 705, 706, 707, 708, 709, 710, 711,
        712, 713, 755, 756, 766, 767, 768, 769, 773, 927, 928, 929, 930, 931, 932, 933, 934, 935, 958, 1081, 1082,
        1083, 1095,
    ]);

    // ocean fishing
    hs.extend([
        721, 730, 731, 732, 733, 734, 770, 771, 772, 773, 774, 775, 952, 953, 954, 955, 956, 957, 1098, 1099, 1100,
    ]);

    // diadem
    hs.extend([753]);

    hs
}

lazy_static::lazy_static! {
    pub static ref IGNORED_CFCS: HashSet<u16> = ignored_cfcs();
}

impl Classifier {
    pub async fn run<R: AsyncRead + Send + Unpin>(mut input: R, error: ErrorChannel) -> Option<Self> {
        match Self::run_impl(&mut input).await {
            Err(e) => {
                error.lock().await.replace(e);
                None
            }
            Ok(d) => Some(d),
        }
    }

    async fn run_impl<R: AsyncRead + Send + Unpin>(input: &mut R) -> Result<Self, ClassifierError> {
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
                    this.zones.insert(territory);
                    this.current_cfc = cfc;
                    if cfc > 0 {
                        if IGNORED_CFCS.contains(&cfc) {
                            return Err(ClassifierError::UnwantedReplay(format!(
                                "CFC {cfc} is in the ignored list"
                            )));
                        }
                        this.cfcs.insert(cfc, Default::default());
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
                                this.cfcs.insert(this.current_cfc, f);
                            }
                        }
                        Err(i) => {
                            warn!("received ContentFlags with unknown backing value: {i:X}")
                        }
                    }
                }
                ReplayFrame::ActorCreate { oid, enemy, nameid } => {
                    if enemy && oid != GENERIC_HELPER {
                        this.enemies.insert((oid, nameid));
                    }
                }
                ReplayFrame::PlayerCreate { instance, class, level } => {
                    players.entry(instance).or_insert(Player { class, level });
                }
                ReplayFrame::PartySlot { slot, instance } => {
                    if slot == 0 && instance != 0 && recorder.is_none() {
                        recorder = Some(instance);
                    }
                }
                ReplayFrame::Version => {}
            }
        }

        this.player = recorder.and_then(|i| players.get(&i).copied());

        Ok(this)
    }

    #[instrument]
    pub fn score(flags: ContentFlags, has_eof: bool) -> i16 {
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
        if has_eof {
            score -= 5;
        }
        score
    }
}

#[tokio::test]
async fn test_classifier() -> Result<(), Box<dyn std::error::Error>> {
    tracing_subscriber::fmt::init();

    let contents = tokio::fs::File::open("tests/DunScaith_BLM100_2026_12_03_21_21_31.log").await?;

    let klass = Classifier::run(contents, Default::default())
        .await
        .expect("classifier error");

    info!("{klass:?}");

    // recorded on BLM 100 (job 25), per the file name
    let player = klass.player.expect("no recording player found");
    assert_eq!((player.class, player.level), (25, 100));

    Ok(())
}
