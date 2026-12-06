use std::pin::{Pin, pin};

use async_compression::tokio::bufread::BrotliDecoder;
use thiserror::Error;
use tokio::io::{AsyncBufRead, AsyncRead, AsyncReadExt, BufReader};

#[derive(Error, Debug)]
pub enum ClassifierError {
    #[error("{0}")]
    Io(#[from] std::io::Error),
    #[error("Unrecognized file header {0:?}")]
    UnrecognizedHeader([u8; 4]),
}

#[derive(Debug)]
pub struct Classifier {
    magic: [u8; 4],
}

impl Classifier {
    pub async fn run<R: AsyncRead + Unpin>(input: R) -> Result<Self, ClassifierError> {
        let mut input = BufReader::new(input);
        let mut magic = [0u8; 4];

        input.read_exact(&mut magic).await?;

        let mut reader: Pin<Box<dyn AsyncRead>> = match &magic {
            b"BLCB" => Box::pin(BrotliDecoder::new(input)),
            b"BLOG" => Box::pin(input),
            _ => return Err(ClassifierError::UnrecognizedHeader(magic)),
        };

        tokio::io::copy(&mut reader, &mut tokio::io::sink()).await?;

        Ok(Self { magic })
    }
}

struct ReplayParser<R> {
    inner: R,
}
