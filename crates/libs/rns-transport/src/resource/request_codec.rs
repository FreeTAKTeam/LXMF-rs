//! `RESOURCE_REQ` body: `0x00` | `0xFF` + last map hash | `0xFE` (RNS 1.6
//! `HASHMAP_IS_EMPTY`), then the resource hash and requested map hashes.

use super::*;

const HASHMAP_IS_EMPTY: u8 = 0xFE;
const HASHMAP_IS_EXHAUSTED: u8 = 0xFF;

impl ResourceRequest {
    pub fn encode(&self) -> Vec<u8> {
        let mut out = Vec::with_capacity(
            1 + MAPHASH_LEN + HASH_SIZE + self.requested_hashes.len() * MAPHASH_LEN,
        );
        if self.hashmap_exhausted {
            // No last hash: the advert carried no hashmap (RNS 1.6).
            if let Some(last) = self.last_map_hash {
                out.push(HASHMAP_IS_EXHAUSTED);
                out.extend_from_slice(&last);
            } else {
                out.push(HASHMAP_IS_EMPTY);
            }
        } else {
            out.push(0x00);
        }
        out.extend_from_slice(self.resource_hash.as_slice());
        for hash in &self.requested_hashes {
            out.extend_from_slice(hash);
        }
        out
    }

    pub fn decode(data: &[u8]) -> Result<Self, RnsError> {
        if data.len() < 1 + HASH_SIZE {
            return Err(RnsError::PacketError);
        }
        let hashmap_exhausted = matches!(data[0], HASHMAP_IS_EXHAUSTED | HASHMAP_IS_EMPTY);
        let mut offset = 1;
        let last_map_hash = if data[0] == HASHMAP_IS_EXHAUSTED {
            if data.len() < 1 + MAPHASH_LEN + HASH_SIZE {
                return Err(RnsError::PacketError);
            }
            let mut last = [0u8; MAPHASH_LEN];
            last.copy_from_slice(&data[offset..offset + MAPHASH_LEN]);
            offset += MAPHASH_LEN;
            Some(last)
        } else {
            None
        };
        let resource_hash = Hash::new(copy_hash(&data[offset..offset + HASH_SIZE])?);
        offset += HASH_SIZE;
        let mut requested_hashes = Vec::new();
        while offset + MAPHASH_LEN <= data.len() {
            let mut entry = [0u8; MAPHASH_LEN];
            entry.copy_from_slice(&data[offset..offset + MAPHASH_LEN]);
            requested_hashes.push(entry);
            offset += MAPHASH_LEN;
        }
        Ok(Self { hashmap_exhausted, last_map_hash, resource_hash, requested_hashes })
    }
}
