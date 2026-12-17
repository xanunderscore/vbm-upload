use std::collections::{HashMap, HashSet};
use std::pin::{Pin, pin};

use async_compression::brotli::EncoderParams;
use async_compression::tokio::bufread::{BrotliDecoder, BrotliEncoder};
use bytes::{Bytes, BytesMut};
use futures_core::Stream;
use thiserror::Error;
use tokio::io::{AsyncRead, AsyncReadExt, AsyncSeekExt, BufReader};
use tokio_stream::StreamExt;
use tokio_util::bytes::TryGetError;
use tokio_util::codec::FramedRead;
use tokio_util::io::StreamReader;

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

impl From<ClassifierError> for std::io::Error {
    fn from(value: ClassifierError) -> Self {
        match value {
            ClassifierError::Io(error) => error,
            ClassifierError::EndOfInput => {
                std::io::Error::new(std::io::ErrorKind::UnexpectedEof, "unexpected end of input")
            }
            other @ (ClassifierError::UnrecognizedHeader { .. }
            | ClassifierError::ParseError { .. }) => {
                std::io::Error::new(std::io::ErrorKind::Other, other)
            }
        }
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

    recorder: Option<u64>,
    players: HashMap<u64, Player>,
}

impl Classifier {
    // pub async fn run<R: AsyncRead + Send + Unpin>(mut input: R) -> Result<Self, ClassifierError> {
    //     let data = Self::run_impl(&mut input).await;

    //     // buffer needs to be fully consumed or the write end can't shutdown
    //     let mut buf = vec![0u8; 64 * 1024];
    //     while input.read(&mut buf).await? > 0 {}

    //     data
    // }

    pub async fn run2<R: AsyncRead + Send + Unpin + 'static>(
        &mut self,
        input: R,
    ) -> Result<impl AsyncRead, ClassifierError> {
        let mut input = BufReader::new(input);
        let mut magic = [0u8; 4];

        if input.read_exact(&mut magic).await.is_err() {
            return Err(ClassifierError::EndOfInput);
        }

        let reader: Pin<Box<dyn AsyncRead + Send>> = match &magic {
            b"BLCB" => Box::pin(BrotliDecoder::new(input)),
            b"BLOG" => Box::pin(input),
            _ => {
                return Err(ClassifierError::UnrecognizedHeader(magic));
            }
        };

        let uncompressed = futures_util::stream::try_unfold(
            (self, FramedRead::new(reader, ReplayCodec::new())),
            |(classifier, mut framed)| async {
                if let Some((m_frame, bytes)) = framed.try_next().await? {
                    debug!("received {} bytes", bytes.len());
                    if let Some(frame) = m_frame {
                        classifier.apply_frame(frame);
                    }
                    <Result<_, std::io::Error>>::Ok(Some((bytes, (classifier, framed))))
                } else {
                    Ok(None)
                }
            },
        );

        let compressed = BrotliEncoder::new(StreamReader::new(uncompressed));

        Ok(tokio::io::AsyncReadExt::chain(&b"BLCB"[..], compressed))
    }

    fn apply_frame(&mut self, frame: ReplayFrame) {
        match frame {
            ReplayFrame::Zone { territory, cfc } => {
                self.zones.insert(territory);
                if cfc > 0 {
                    self.cfcs.insert(cfc);
                }
            }
            ReplayFrame::ActorCreate { oid, enemy, nameid } => {
                if enemy && oid != 0x233C {
                    self.enemies.insert((oid, nameid));
                }
            }
            ReplayFrame::PlayerCreate {
                instance,
                class,
                level,
            } => {
                self.players
                    .entry(instance)
                    .or_insert(Player { class, level });
            }
            ReplayFrame::PartySlot { slot, instance } => {
                if slot == 0 && instance != 0 && self.recorder.is_none() {
                    self.recorder = Some(instance);
                }
            }
            ReplayFrame::Version => {}
        }
    }
}

#[tokio::test]
async fn test_classifier() -> Result<(), Box<dyn std::error::Error>> {
    use crc32fast::Hasher;

    tracing_subscriber::fmt::init();

    let mut contents =
        tokio::fs::File::open("tests/DunScaith_BLM100_2026_12_03_21_21_31.log").await?;

    let mut c1 = Hasher::new();

    let mut bytes = BytesMut::with_capacity(10 * 1024 * 1024);

    while contents.read_buf(&mut bytes).await? > 0 {
        c1.update(&bytes.split());
    }

    let crc_file = c1.finalize();

    contents.seek(std::io::SeekFrom::Start(0)).await?;

    let mut c2 = Hasher::new();

    let mut klass = Classifier::default();

    let mut stream = pin!(klass.run2(contents).await?);

    while stream.read_buf(&mut bytes).await? > 0 {
        c2.update(&bytes.split());
    }

    let crc_stream = c2.finalize();

    assert_eq!(crc_file, crc_stream);

    /*
    let klass = Classifier::run(contents).await.map_err(|e| {
        error!("{e}");
        e
    })?;

    info!("{klass:?}");

    // recorded on BLM 100 (job 25), per the file name
    let player = klass.player.expect("no recording player found");
    assert_eq!((player.class, player.level), (25, 100));
    */

    Ok(())
}
