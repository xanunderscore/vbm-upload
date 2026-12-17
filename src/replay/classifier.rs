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
}

impl From<TryGetError> for ClassifierError {
    fn from(_: TryGetError) -> Self {
        Self::EndOfInput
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
    pub cfcs: HashSet<u16>,
    pub enemies: HashSet<(u32, u32)>,

    pub eof: bool,
}

pub type ErrorChannel = Arc<Mutex<Option<ClassifierError>>>;

const GENERIC_HELPER: u32 = 0x233C;

impl Classifier {
    pub async fn run<R: AsyncRead + Send + Unpin>(mut input: R, killswitch: ErrorChannel) -> Option<Self> {
        match Self::run_impl(&mut input).await {
            Err(e) => {
                killswitch.lock().await.replace(e);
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
                    if cfc > 0 {
                        this.cfcs.insert(cfc);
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
