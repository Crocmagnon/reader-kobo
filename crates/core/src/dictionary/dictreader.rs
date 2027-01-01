//! Open and read .dict or .dict.dz files.
//!
//! This module contains traits and structs to work with uncompressed .dict and compressed .dict.dz
//! files. These files contain the actual dictionary content. While these readers return the
//! definitions, they do not do any post-processing. Definitions are normally plain text, but they
//! could be HTML, or anything else, in theory (although plain text is the de facto default).
//!
//! To understand some of the constants defined in this module or to understand the internals of
//! the DictReaderDz struct, it is advisable to have a brief look at
//! [the GZip standard](https://tools.ietf.org/html/rfc1952).

use std::ffi::OsStr;
use std::fs::File;
use std::io;
use std::io::{BufRead, BufReader, Read, Seek, SeekFrom};
use std::path::Path;

use super::errors::DictError;

/// Limit size of a word buffer, so that malicious index files cannot request too much memory for a
/// translation.
pub static MAX_BYTES_FOR_BUFFER: u64 = 1_048_576; // No headword definition is larger than 1M.

/// Byte mask to query for existence of FEXTRA field in the flags byte of a `.dz` file.
pub static GZ_FEXTRA: u8 = 0b0000_0100;
/// Byte mask to query for the existence of a file name in a `.dz` file.
pub static GZ_FNAME: u8 = 0b0000_1000; // Indicates whether a file name is contained in the archive.
/// Byte mask to query for the existence of a comment in a `.dz` file.
pub static GZ_COMMENT: u8 = 0b0001_0000; // Indicates, whether a comment is present.
/// Byte mask to detect that a comment is contained in a `.dz` file.
pub static GZ_FHCRC: u8 = 0b0000_0010;

/// A dictionary (content) reader.
///
/// This type abstracts from the underlying seek operations required for lookup
/// of headwords and provides easy methods to search for a word given a certain
/// offset and length. Users of a type which implements this trait don't need to care about compression
/// of the dictionary.
pub trait DictReader: Send {
    /// Fetch the definition from the dictionary at offset and length.
    fn fetch_definition(&mut self, start_offset: u64, length: u64) -> Result<String, DictError>;
}

/// Raw Dict reader.
///
/// This reader can read uncompressed .dict files.
pub struct DictReaderRaw<B: Read + Seek> {
    dict_data: B,
    total_length: u64,
}

impl<B: Read + Seek> DictReaderRaw<B> {
    /// Get a new DictReader from a Reader.
    pub fn new(mut dict_data: B) -> Result<DictReaderRaw<B>, DictError> {
        let end = dict_data.seek(SeekFrom::End(0))?;
        Ok(DictReaderRaw {
            dict_data,
            total_length: end,
        })
    }
}

impl<B: Read + Seek + Send> DictReader for DictReaderRaw<B> {
    /// Fetch definition from dictionary.
    fn fetch_definition(&mut self, start_offset: u64, length: u64) -> Result<String, DictError> {
        if length > MAX_BYTES_FOR_BUFFER {
            return Err(DictError::MemoryError);
        }

        if start_offset
            .checked_add(length)
            .is_none_or(|end| end > self.total_length)
        {
            return Err(DictError::IoError(io::Error::new(
                io::ErrorKind::UnexpectedEof,
                "a \
                      seek beyond the end of uncompressed data was requested",
            )));
        }

        self.dict_data.seek(SeekFrom::Start(start_offset))?;
        let mut read_data = vec![0; length as usize];
        let bytes_read = self.dict_data.read(read_data.as_mut_slice())? as u64;
        if bytes_read != length {
            // reading from end of file?
            return Err(DictError::IoError(io::Error::new(
                io::ErrorKind::UnexpectedEof,
                "seek beyond end of file",
            )));
        }
        Ok(String::from_utf8(read_data)?)
    }
}

/// Load a `DictReader` from file.
///
/// This function loads a `Dictreader` from a file and transparently selects
/// the correct reader using the file type extension, so the callee doesn't need to care about
/// compression (`.dz`).
///
/// # Errors
///
/// The function can return a `DictError`, which can either occur if a I/O error occurs, or when
/// the GZ compressed file is invalid.
pub fn load_dict<P: AsRef<Path>>(path: P) -> Result<Box<dyn DictReader>, DictError> {
    if path.as_ref().extension() == Some(OsStr::new("dz")) {
        let reader = File::open(path)?;
        Ok(Box::new(DictReaderDz::new(reader)?))
    } else {
        let reader = BufReader::new(File::open(path)?);
        Ok(Box::new(DictReaderRaw::new(reader)?))
    }
}

/// Gzip Dict reader
///
/// This reader can read compressed .dict files with the file name suffix .dz.
/// This format is documented in RFC 1952 and in `man dictzip`. An example implementation can be
/// found in the dict daemon (dictd) in `data.c`.
pub struct DictReaderDz<B: Read + Seek> {
    /// Compressed DZ dictionary.
    dzdict: B,
    /// Length of an uncompressed chunk.
    uchunk_length: usize,
    /// End of compressed data.
    end_compressed_data: usize,
    /// Offsets in file where a new compressed chunk starts.
    chunk_offsets: Vec<usize>,
    /// Total size of uncompressed file.
    ufile_length: u64, // Has u64 to be quicker in comparing to offsets.
}

#[derive(Debug)]
// A (GZ) chunk, representing length and offset withing the compressed file.
struct Chunk {
    offset: usize,
    length: usize,
}

impl<B: Read + Seek> DictReaderDz<B> {
    /// Get a new DictReader from a Reader.
    pub fn new(dzdict: B) -> Result<DictReaderDz<B>, DictError> {
        let mut buffered_dzdict = BufReader::new(dzdict);
        let mut header = vec![0u8; 12];
        buffered_dzdict.read_exact(&mut header)?;
        if header[0..2] != [0x1F, 0x8B] {
            return Err(DictError::InvalidFileFormat(
                "Not in gzip format".into(),
                None,
            ));
        }

        let flags = &header[3]; // Bitmap of gzip attributes.
        if (flags & GZ_FEXTRA) == 0 {
            // Check whether FLG.FEXTRA is set.
            return Err(DictError::InvalidFileFormat(
                "Extra flag (FLG.FEXTRA) \
                       not set, not in gzip + dzip format"
                    .into(),
                None,
            ));
        }

        // Read XLEN, length of extra FEXTRA field.
        let xlen = u16::from_le_bytes([header[10], header[11]]);

        // Read FEXTRA data.
        let mut fextra = vec![0u8; xlen as usize];
        buffered_dzdict.read_exact(&mut fextra)?;

        // Ten bytes come before the chunk lengths.
        if fextra.len() < 10 || fextra[0..2] != [b'R', b'A'] {
            return Err(DictError::InvalidFileFormat(
                "No dictzip info found in FEXTRA \
                    header (behind XLEN, in SI1SI2 fields)"
                    .into(),
                None,
            ));
        }

        let length_subfield = u16::from_le_bytes([fextra[2], fextra[3]]);
        if length_subfield != xlen - 4 {
            return Err(DictError::InvalidFileFormat(
                "Subfield length not matching the FEXTRA field".into(),
                None,
            ));
        }
        let subf_version = u16::from_le_bytes([fextra[4], fextra[5]]);
        if subf_version != 1 {
            return Err(DictError::InvalidFileFormat(
                "Unimplemented dictzip \
                     version, only ver 1 supported"
                    .into(),
                None,
            ));
        }

        // Before compression, the file is split into evenly-sized chunks and the size information
        // is put right after the version information:
        let uchunk_length = u16::from_le_bytes([fextra[6], fextra[7]]);
        // Number of chunks in the file.
        let chunk_count = u16::from_le_bytes([fextra[8], fextra[9]]);
        if chunk_count == 0 || uchunk_length == 0 {
            return Err(DictError::InvalidFileFormat(
                "No compressed chunks in \
                    file or broken header information"
                    .into(),
                None,
            ));
        }

        // Compute number of possible chunks which would fit into the FEXTRA field; used for
        // validity check. The first 10 bytes of FEXTRA are header information, the rest are 2-byte,
        // little-endian numbers.
        let numbers_chunks_which_would_fit = ((fextra.len() - 10) / 2) as u16; // each chunk represented by u16 == 2 bytes
                                                                               // Check that number of claimed chunks fits within given size for subfield.
        if numbers_chunks_which_would_fit != chunk_count {
            return Err(DictError::InvalidFileFormat(
                format!(
                    "Expected {} chunks \
                      according to dictzip header, but the FEXTRA field can \
                      accomodate {}; possibly broken file",
                    chunk_count, numbers_chunks_which_would_fit
                ),
                None,
            ));
        }

        // If file name bit set, seek beyond the 0-terminated file name, we don't care.
        if (flags & GZ_FNAME) != 0 {
            let mut tmp = Vec::new();
            buffered_dzdict.read_until(b'\0', &mut tmp)?;
        }

        // Seek past comment, if any.
        if (flags & GZ_COMMENT) != 0 {
            let mut tmp = Vec::new();
            buffered_dzdict.read_until(b'\0', &mut tmp)?;
        }

        // Skip CRC stuff, 2 bytes.
        if (flags & GZ_FHCRC) != 0 {
            buffered_dzdict.seek(SeekFrom::Current(2))?;
        }

        // Save length of each compressed chunk.
        let mut chunk_offsets = Vec::with_capacity(chunk_count as usize);
        // Save position of last compressed byte (this is NOT EOF, could be followed by CRC checksum).
        let mut end_compressed_data = buffered_dzdict.seek(SeekFrom::Current(0))? as usize;
        // After the various header bytes parsed above, the list of chunk lengths can be found (slice for easier indexing).
        let chunks_from_header = &fextra[10usize..(10 + chunk_count * 2) as usize];

        for length in chunks_from_header.chunks_exact(2) {
            chunk_offsets.push(end_compressed_data);
            end_compressed_data += usize::from(u16::from_le_bytes([length[0], length[1]]));
        }
        assert_eq!(chunk_offsets.len() as u16, chunk_count, "The read number of compressed chunks in \
                the .dz file must be equivalent to the number of chunks actually found in the file.\n");

        // Read uncompressed file length.
        buffered_dzdict.seek(SeekFrom::Start(end_compressed_data as u64))?;
        let mut uncompressed = [0; 4];
        buffered_dzdict.read_exact(&mut uncompressed)?;
        let uncompressed = i32::from_le_bytes(uncompressed);

        Ok(DictReaderDz {
            dzdict: buffered_dzdict.into_inner(),
            chunk_offsets,
            end_compressed_data,
            uchunk_length: uchunk_length as usize,
            ufile_length: uncompressed as u64,
        })
    }

    fn get_chunks_for(&self, start_offset: u64, length: u64) -> Result<Vec<Chunk>, DictError> {
        let mut chunks = Vec::new();
        // In `u64`: an offset beyond 4 GiB does not fit in a 32-bit `usize`.
        let uchunk_length = self.uchunk_length as u64;
        let start_chunk = start_offset / uchunk_length;
        // The chunk of the last byte: the one after it may not exist.
        let end_chunk = (start_offset + length).saturating_sub(1) / uchunk_length;
        for id in start_chunk..=end_chunk {
            let Some((id, &offset)) = usize::try_from(id)
                .ok()
                .and_then(|id| Some((id, self.chunk_offsets.get(id)?)))
            else {
                return Err(DictError::InvalidFileFormat(
                    "Definition beyond the last chunk".into(),
                    None,
                ));
            };
            let chunk_length = match self.chunk_offsets.get(id + 1) {
                Some(next) => next - offset,
                None => self.end_compressed_data - offset,
            };
            chunks.push(Chunk {
                offset,
                length: chunk_length,
            });
        }

        Ok(chunks)
    }

    // Inflate a dictdz chunk.
    fn inflate(&self, data: Vec<u8>) -> Result<Vec<u8>, DictError> {
        let mut decoder = flate2::Decompress::new(false);
        let mut decoded = vec![0u8; self.uchunk_length];
        decoder.decompress(
            data.as_slice(),
            decoded.as_mut_slice(),
            flate2::FlushDecompress::None,
        )?;
        Ok(decoded)
    }
}

impl<B: Read + Seek + Send> DictReader for DictReaderDz<B> {
    // Fetch definition from the dictionary.
    fn fetch_definition(&mut self, start_offset: u64, length: u64) -> Result<String, DictError> {
        if length > MAX_BYTES_FOR_BUFFER {
            return Err(DictError::MemoryError);
        }
        if start_offset
            .checked_add(length)
            .is_none_or(|end| end > self.ufile_length)
        {
            return Err(DictError::IoError(io::Error::new(
                io::ErrorKind::UnexpectedEof,
                "a \
                      seek beyond the end of uncompressed data was requested",
            )));
        }
        let mut data = Vec::new();
        for chunk in self.get_chunks_for(start_offset, length)? {
            let pos = self.dzdict.seek(SeekFrom::Start(chunk.offset as u64))?;
            if pos != (chunk.offset as u64) {
                return Err(DictError::IoError(io::Error::new(
                    io::ErrorKind::Other,
                    format!(
                        "attempted to seek to {} but new position is {}",
                        chunk.offset, pos
                    ),
                )));
            }
            let mut definition = vec![0u8; chunk.length];
            self.dzdict.read_exact(&mut definition)?;
            data.push(self.inflate(definition)?);
        }

        // Cut definition, convert to string.
        let cut_front = (start_offset % self.uchunk_length as u64) as usize;
        let data = data
            .concat()
            .get(cut_front..cut_front + length as usize)
            .ok_or_else(|| {
                DictError::InvalidFileFormat("Definition beyond the last chunk".into(), None)
            })?
            .to_vec();
        Ok(String::from_utf8(data)?)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Cursor;

    const TEXT: &str = "abcdefghij";

    // A dictzip file of `TEXT` cut in chunks of four bytes.
    fn dz() -> Vec<u8> {
        dz_of(TEXT)
    }

    fn dz_of(text: &str) -> Vec<u8> {
        let mut compressor = flate2::Compress::new(flate2::Compression::default(), false);
        let chunks: Vec<Vec<u8>> = text
            .as_bytes()
            .chunks(4)
            .map(|chunk| {
                let mut out = Vec::with_capacity(64);
                compressor
                    .compress_vec(chunk, &mut out, flate2::FlushCompress::Full)
                    .unwrap();
                out
            })
            .collect();
        let field = 6 + 2 * chunks.len() as u16;
        let mut file = vec![0x1F, 0x8B, 8, GZ_FEXTRA, 0, 0, 0, 0, 0, 3];
        file.extend((field + 4).to_le_bytes());
        file.extend(*b"RA");
        for number in [field, 1, 4, chunks.len() as u16] {
            file.extend(number.to_le_bytes());
        }
        for chunk in &chunks {
            file.extend((chunk.len() as u16).to_le_bytes());
        }
        file.extend(chunks.concat());
        file.extend((text.len() as i32).to_le_bytes());
        file
    }

    fn fetch(file: Vec<u8>, start: u64, length: u64) -> Result<String, DictError> {
        DictReaderDz::new(Cursor::new(file))?.fetch_definition(start, length)
    }

    #[test]
    fn a_compressed_dictionary_is_read_across_its_chunks() {
        assert_eq!(fetch(dz(), 2, 7).unwrap(), "cdefghi");
    }

    #[test]
    fn a_definition_may_end_on_the_last_byte_of_a_full_chunk() {
        let file = dz_of("abcdefghijkl");
        assert_eq!(fetch(file.clone(), 8, 4).unwrap(), "ijkl");
        assert_eq!(fetch(file.clone(), 2, 10).unwrap(), "cdefghijkl");
        assert_eq!(fetch(file.clone(), 4, 4).unwrap(), "efgh");
        assert_eq!(fetch(file, 8, 0).unwrap(), "");
    }

    #[test]
    fn a_truncated_dictionary_is_an_error() {
        let file = dz();
        for length in 0..file.len() {
            assert!(
                DictReaderDz::new(Cursor::new(file[..length].to_vec())).is_err(),
                "{length}"
            );
        }
    }

    #[test]
    fn a_damaged_header_is_an_error() {
        // XLEN, the subfield length, the chunk length and the chunk count.
        for (offset, value) in [(10, 0), (10, 2), (10, 8), (14, 3), (18, 0), (20, 9)] {
            let mut file = dz();
            file[offset] = value;
            assert!(fetch(file, 2, 7).is_err(), "byte {offset} set to {value}");
        }
    }

    // On the 32-bit e-reader, these offsets do not fit in a `usize`.
    #[test]
    fn an_offset_beyond_four_gibibytes_is_an_error() {
        let mut file = dz();
        let size = file.len() - 4;
        file[size..].copy_from_slice(&(-1i32).to_le_bytes());
        for start in [(1 << 32) - 2, (1 << 32) + 2] {
            assert!(fetch(file.clone(), start, 4).is_err(), "{start}");
        }
    }

    #[test]
    fn a_size_beyond_the_chunks_is_an_error() {
        let mut file = dz();
        let size = file.len() - 4;
        file[size..].copy_from_slice(&(-1i32).to_le_bytes());
        assert!(fetch(file, 100, 4).is_err());
        assert!(fetch(dz(), u64::MAX, 4).is_err());
    }
}
