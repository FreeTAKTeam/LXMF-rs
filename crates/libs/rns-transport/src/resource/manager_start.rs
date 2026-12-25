impl ResourceManager {
    pub fn new() -> Self {
        Self::new_with_config(
            Duration::from_secs(DEFAULT_RESOURCE_RETRY_INTERVAL_SECS),
            DEFAULT_RESOURCE_MAX_RETRIES,
        )
    }

    pub fn new_with_config(retry_interval: Duration, retry_limit: u8) -> Self {
        Self {
            pending_outgoing: HashMap::new(),
            outgoing: HashMap::new(),
            outgoing_segment_chains: HashMap::new(),
            segment_builds_wanted: std::sync::Arc::default(),
            incoming: HashMap::new(),
            incoming_segments: HashMap::new(),
            events: Vec::new(),
            outbound_completions: HashMap::new(),
            retry_interval,
            retry_limit,
            link_stats: HashMap::new(),
            link_admission: HashMap::new(),
            link_sinks: HashMap::new(),
        }
    }

    pub fn start_send(
        &mut self,
        link: &Link,
        data: Vec<u8>,
        metadata: Option<Vec<u8>>,
    ) -> Result<(Hash, Packet), RnsError> {
        self.start_segmented_send(
            link,
            data,
            metadata,
            None,
            false,
            DEFAULT_RESOURCE_INTERFACE_MTU,
        )
    }

    pub fn start_send_with_mtu(
        &mut self,
        link: &Link,
        data: Vec<u8>,
        metadata: Option<Vec<u8>>,
        interface_mtu: usize,
    ) -> Result<(Hash, Packet), RnsError> {
        self.start_segmented_send(link, data, metadata, None, false, interface_mtu)
    }

    pub fn start_send_with_options(
        &mut self,
        link: &Link,
        data: Vec<u8>,
        metadata: Option<Vec<u8>>,
        request_id: Option<Vec<u8>>,
        is_response: bool,
    ) -> Result<(Hash, Packet), RnsError> {
        self.start_segmented_send(
            link,
            data,
            metadata,
            request_id,
            is_response,
            DEFAULT_RESOURCE_INTERFACE_MTU,
        )
    }

    pub fn start_send_with_options_mtu(
        &mut self,
        link: &Link,
        data: Vec<u8>,
        metadata: Option<Vec<u8>>,
        request_id: Option<Vec<u8>>,
        is_response: bool,
        interface_mtu: usize,
    ) -> Result<(Hash, Packet), RnsError> {
        self.start_segmented_send(
            link,
            data,
            metadata,
            request_id,
            is_response,
            interface_mtu,
        )
    }

    /// Start a resource from a synchronous reader without retaining the
    /// complete split payload in memory. `data_size` is the exact number of
    /// logical data bytes the reader will provide; metadata is accounted for
    /// in the wire size just like the `Vec<u8>` APIs.
    pub fn start_send_from_reader<R: Read + Send + Sync + 'static>(
        &mut self,
        link: &Link,
        reader: R,
        data_size: u64,
        metadata: Option<Vec<u8>>,
    ) -> Result<(Hash, Packet), RnsError> {
        self.start_send_from_reader_with_options_mtu(
            link,
            reader,
            data_size,
            metadata,
            None,
            false,
            DEFAULT_RESOURCE_INTERFACE_MTU,
            true,
        )
    }

    /// Reader-backed variant with an explicit interface MTU.
    pub fn start_send_from_reader_with_mtu<R: Read + Send + Sync + 'static>(
        &mut self,
        link: &Link,
        reader: R,
        data_size: u64,
        metadata: Option<Vec<u8>>,
        interface_mtu: usize,
    ) -> Result<(Hash, Packet), RnsError> {
        self.start_send_from_reader_with_options_mtu(
            link,
            reader,
            data_size,
            metadata,
            None,
            false,
            interface_mtu,
            true,
        )
    }

    /// Fully parameterized reader-backed send for request/response resources.
    #[allow(clippy::too_many_arguments)]
    pub fn start_send_from_reader_with_options_mtu<R: Read + Send + Sync + 'static>(
        &mut self,
        link: &Link,
        reader: R,
        data_size: u64,
        metadata: Option<Vec<u8>>,
        request_id: Option<Vec<u8>>,
        is_response: bool,
        interface_mtu: usize,
        auto_compress: bool,
    ) -> Result<(Hash, Packet), RnsError> {
        let prepared = Self::prepare_send_from_reader(
            link,
            reader,
            data_size,
            metadata,
            request_id,
            is_response,
            interface_mtu,
            auto_compress,
        )?;
        Ok(self.track_prepared(prepared))
    }

    fn start_segmented_send(
        &mut self,
        link: &Link,
        data: Vec<u8>,
        metadata: Option<Vec<u8>>,
        request_id: Option<Vec<u8>>,
        is_response: bool,
        interface_mtu: usize,
    ) -> Result<(Hash, Packet), RnsError> {
        let prepared =
            Self::prepare_send(link, data, metadata, request_id, is_response, interface_mtu)?;
        Ok(self.track_prepared(prepared))
    }

    /// Everything a send needs done *before* the manager is touched.
    ///
    /// Deliberately an associated function: it takes no `&self` and no
    /// `&mut self`, which is what lets a caller run it without holding the
    /// transport handler lock. All of the expensive work lives here —
    /// compression, encryption, chunking, hashing — while [`track_prepared`]
    /// is a pair of map inserts.
    ///
    /// [`track_prepared`]: ResourceManager::track_prepared
    pub fn prepare_send(
        link: &Link,
        data: Vec<u8>,
        metadata: Option<Vec<u8>>,
        request_id: Option<Vec<u8>>,
        is_response: bool,
        interface_mtu: usize,
    ) -> Result<PreparedSend, RnsError> {
        Self::prepare_send_with_compression(
            link,
            data,
            metadata,
            request_id,
            is_response,
            interface_mtu,
            true,
        )
    }

    /// Prepare a resource from a synchronous reader. Only the first segment
    /// is read before the prepared send is tracked; later segments are read
    /// one ahead of the segment in flight.
    #[allow(clippy::too_many_arguments)]
    pub fn prepare_send_from_reader<R: Read + Send + Sync + 'static>(
        link: &Link,
        reader: R,
        data_size: u64,
        metadata: Option<Vec<u8>>,
        request_id: Option<Vec<u8>>,
        is_response: bool,
        interface_mtu: usize,
        auto_compress: bool,
    ) -> Result<PreparedSend, RnsError> {
        Self::prepare_sealed_from_reader(
            &LinkSealer::new(link)?,
            reader,
            data_size,
            metadata,
            request_id,
            is_response,
            interface_mtu,
            auto_compress,
        )
    }

    #[allow(clippy::too_many_arguments)]
    pub(crate) fn prepare_sealed_from_reader<R: Read + Send + Sync + 'static>(
        link: &LinkSealer,
        reader: R,
        data_size: u64,
        metadata: Option<Vec<u8>>,
        request_id: Option<Vec<u8>>,
        is_response: bool,
        interface_mtu: usize,
        auto_compress: bool,
    ) -> Result<PreparedSend, RnsError> {
        let metadata_size = metadata
            .as_ref()
            .map(|value| value.len().saturating_add(3))
            .unwrap_or(0);
        let total_size = (metadata_size as u64)
            .checked_add(data_size)
            .ok_or(RnsError::InvalidArgument)?;
        // The reference's 64 MiB bound controls compression work, not
        // admission. Split resources retain the reader and only read the
        // segment currently being advertised.
        let compress_resource = auto_compress && data_size <= AUTO_COMPRESS_MAX_SIZE as u64;

        let mut reader: Box<dyn Read + Send + Sync> = Box::new(reader);
        if total_size <= MAX_EFFICIENT_SIZE as u64 {
            let data_len = usize::try_from(data_size).map_err(|_| RnsError::InvalidArgument)?;
            let data = read_resource_reader(reader.as_mut(), data_len)?;
            let sender = ResourceSender::new_with_options_mtu_and_compression(
                link,
                data,
                metadata,
                request_id,
                is_response,
                interface_mtu,
                compress_resource,
            )?;
            return Ok(PreparedSend { first: sender, pending: None });
        }
        if metadata_size >= MAX_EFFICIENT_SIZE {
            return Err(RnsError::InvalidArgument);
        }

        let total_segments = u32::try_from(
            total_size.div_ceil(MAX_EFFICIENT_SIZE as u64),
        )
        .map_err(|_| RnsError::InvalidArgument)?;
        let first_data_len = ((MAX_EFFICIENT_SIZE - metadata_size) as u64).min(data_size);
        let first_data_len =
            usize::try_from(first_data_len).map_err(|_| RnsError::InvalidArgument)?;
        let first_data = read_resource_reader(reader.as_mut(), first_data_len)?;
        let first = ResourceSender::new_segment_with_options_mtu_and_compression(
            link,
            first_data,
            metadata,
            request_id.clone(),
            is_response,
            interface_mtu,
            None,
            1,
            total_segments,
            Some(total_size),
            compress_resource,
        )?;
        let original_hash = first.original_hash;
        Ok(PreparedSend {
            pending: Some(PendingSegments {
                sealer: link.clone(),
                source: PendingSegmentSource::Reader {
                    reader,
                    remaining: data_size.saturating_sub(first_data_len as u64),
                },
                next_segment_index: 2,
                total_segments,
                total_size,
                request_id,
                is_response,
                interface_mtu,
                original_hash,
                auto_compress: compress_resource,
                app_flag: false,
            }),
            first,
        })
    }

    pub fn prepare_send_with_compression(
        link: &Link,
        data: Vec<u8>,
        metadata: Option<Vec<u8>>,
        request_id: Option<Vec<u8>>,
        is_response: bool,
        interface_mtu: usize,
        auto_compress: bool,
    ) -> Result<PreparedSend, RnsError> {
        Self::prepare_sealed(
            &LinkSealer::new(link)?,
            data,
            metadata,
            request_id,
            is_response,
            interface_mtu,
            auto_compress,
        )
    }

    /// [`Self::prepare_send_with_compression`] without the Link, so that its
    /// lock is not needed either.
    pub(crate) fn prepare_sealed(
        link: &LinkSealer,
        data: Vec<u8>,
        metadata: Option<Vec<u8>>,
        request_id: Option<Vec<u8>>,
        is_response: bool,
        interface_mtu: usize,
        auto_compress: bool,
    ) -> Result<PreparedSend, RnsError> {
        let metadata_size = metadata
            .as_ref()
            .map(|value| value.len().saturating_add(3))
            .unwrap_or(0);
        let total_size = metadata_size.checked_add(data.len()).ok_or(RnsError::InvalidArgument)?;
        if total_size <= MAX_EFFICIENT_SIZE {
            let sender = ResourceSender::new_with_options_mtu_and_compression(
                link,
                data,
                metadata,
                request_id,
                is_response,
                interface_mtu,
                auto_compress,
            )?;
            return Ok(PreparedSend { first: sender, pending: None });
        }
        if metadata_size >= MAX_EFFICIENT_SIZE {
            return Err(RnsError::InvalidArgument);
        }

        let total_segments = u32::try_from(total_size.div_ceil(MAX_EFFICIENT_SIZE))
            .map_err(|_| RnsError::InvalidArgument)?;
        let compress_resource = auto_compress && data.len() <= AUTO_COMPRESS_MAX_SIZE;
        let first_data_len = (MAX_EFFICIENT_SIZE - metadata_size).min(data.len());
        let first = ResourceSender::new_segment_with_options_mtu_and_compression(
            link,
            data[..first_data_len].to_vec(),
            metadata,
            request_id.clone(),
            is_response,
            interface_mtu,
            None,
            1,
            total_segments,
            Some(total_size as u64),
            compress_resource,
        )?;
        let original_hash = first.original_hash;
        // Only segment 1 is built here. The rest follow one at a time while
        // the preceding segment is in flight — see `segment_chain`.
        Ok(PreparedSend {
            pending: Some(PendingSegments {
                sealer: link.clone(),
                source: PendingSegmentSource::InMemory { data, offset: first_data_len },
                next_segment_index: 2,
                total_segments,
                total_size: total_size as u64,
                request_id,
                is_response,
                interface_mtu,
                original_hash,
                auto_compress: compress_resource,
                app_flag: false,
            }),
            first,
        })
    }

    /// Takes ownership of a [`prepare_send`] result and returns the
    /// advertisement to dispatch.
    ///
    /// Cheap by construction — two map inserts and a clone of an
    /// already-built packet — so it is safe to call with the handler lock
    /// held.
    ///
    /// [`prepare_send`]: ResourceManager::prepare_send
    pub fn track_prepared(&mut self, prepared: PreparedSend) -> (Hash, Packet) {
        let PreparedSend { first, pending } = prepared;
        if let Some(pending) = pending {
            self.outgoing_segment_chains.insert(pending.original_hash, SegmentChain::new(pending));
        }
        let resource_hash = first.resource_hash;
        let packet = first.advertisement_packet();
        self.pending_outgoing.insert(resource_hash, first);
        (resource_hash, packet)
    }
}
