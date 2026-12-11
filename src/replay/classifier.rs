use std::{collections::HashSet, pin::Pin};

use async_compression::tokio::bufread::BrotliDecoder;
use thiserror::Error;
use tokio::io::{AsyncRead, AsyncReadExt, BufReader};
use tokio_stream::StreamExt;
use tokio_util::bytes::TryGetError;
use tokio_util::codec::FramedRead;

use crate::replay::codec::{ReplayCodec, ReplayFrame};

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
}

impl Classifier {
    pub async fn run<R: AsyncRead + Send + Unpin>(input: R) -> Result<Self, ClassifierError> {
        let mut input = BufReader::new(input);
        let mut magic = [0u8; 4];

        input.read_exact(&mut magic).await?;

        let mut reader: Pin<Box<dyn AsyncRead + Send>> = match &magic {
            b"BLCB" => Box::pin(BrotliDecoder::new(input)),
            b"BLOG" => Box::pin(input),
            _ => return Err(ClassifierError::UnrecognizedHeader(magic)),
        };

        Self::run_impl(&mut reader).await
    }

    async fn run_impl<R: AsyncRead + Unpin>(parser: &mut R) -> Result<Self, ClassifierError> {
        let mut this = Classifier::default();

        let mut framed = FramedRead::new(parser, ReplayCodec::new());

        while let Some(frame) = framed.try_next().await? {
            match frame {
                ReplayFrame::Zone { territory, cfc } => {
                    this.zones.insert(territory);
                    if cfc > 0 {
                        this.cfcs.insert(cfc);
                    }
                }
                ReplayFrame::ActorCreate { oid, enemy, nameid } => {
                    if enemy && oid != 0x233C {
                        this.enemies.insert((oid, nameid));
                    }
                }
                ReplayFrame::Player { class, level } => {
                    if this.player.is_some() {
                        warn!("player was already set, this shouldn't happen");
                    }
                    this.player = Some(Player { class, level });
                }
                ReplayFrame::Version => {}
            }
        }

        Ok(this)
    }
}

#[tokio::test]
async fn test_classifier() -> Result<(), Box<dyn std::error::Error>> {
    env_logger::init_from_env(env_logger::Env::default().default_filter_or("debug"));

    let contents = tokio::fs::File::open("tests/DunScaith_BLM100_2026_12_03_21_21_31.log").await?;

    let klass = Classifier::run(contents).await.map_err(|e| {
        error!("{e}");
        e
    })?;

    info!("{klass:?}");

    Ok(())
}
