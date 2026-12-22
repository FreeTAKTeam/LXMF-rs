fn parse_python_int_u64(value: &JsonValue) -> Result<u64, &'static str> {
    if let Some(value) = value.as_u64() {
        Ok(value)
    } else if let Some(value) = value.as_i64() {
        Ok(u64::try_from(value.max(0)).unwrap_or(0))
    } else if let Some(value) = value.as_f64() {
        let value = value.max(0.0).trunc();
        if value.is_finite() && value <= u64::MAX as f64 {
            Ok(value as u64)
        } else {
            Err("float value out of u64 range")
        }
    } else if let Some(value) = value.as_bool() {
        Ok(u64::from(value))
    } else if let Some(value) = value.as_str() {
        let parsed = value.trim().parse::<i64>().map_err(|_| "invalid integer string")?;
        Ok(u64::try_from(parsed.max(0)).unwrap_or(0))
    } else {
        Err("unsupported JSON type for integer")
    }
}

fn parse_python_int_u8(value: &JsonValue) -> Result<u8, &'static str> {
    u8::try_from(parse_python_int_u32(value)?).map_err(|_| "value out of u8 range")
}

fn parse_python_timestamp_i64(value: &JsonValue) -> Result<i64, &'static str> {
    if let Some(value) = value.as_i64() {
        Ok(value)
    } else if let Some(value) = value.as_u64() {
        i64::try_from(value).map_err(|_| "timestamp exceeds i64 range")
    } else if let Some(value) = value.as_f64() {
        let value = value.trunc();
        if value.is_finite() && value >= i64::MIN as f64 && value <= i64::MAX as f64 {
            Ok(value as i64)
        } else {
            Err("invalid timestamp")
        }
    } else {
        Err("invalid timestamp")
    }
}

fn bytes_to_kilobytes(value: u32) -> f64 {
    f64::from(value) / 1000.0
}

fn bytes_to_python_sync_limit_kilobytes(value: u32) -> u32 {
    if value == 0 {
        0
    } else {
        value.saturating_add(999) / 1000
    }
}

fn default_true() -> bool {
    true
}

fn default_autopeer_maxdepth() -> u32 {
    6
}

fn default_propagation_stamp_cost_flexibility() -> PropagationCost {
    PropagationCost::DEFAULT_FLEXIBILITY
}

fn default_delivery_transfer_limit() -> u32 {
    1000
}

fn default_propagation_transfer_limit() -> u32 {
    256
}

fn default_propagation_sync_limit() -> u32 {
    10240
}

fn default_message_storage_limit_mb() -> Option<u64> {
    Some(DEFAULT_MESSAGE_STORAGE_LIMIT_MB)
}

fn default_peer_entry_limit() -> u64 {
    DEFAULT_PEER_ENTRY_LIMIT
}

fn default_peer_entry_limit_per_peer() -> u64 {
    DEFAULT_PEER_ENTRY_LIMIT_PER_PEER
}

fn default_peer_entry_ttl_secs() -> u64 {
    DEFAULT_PEER_ENTRY_TTL_SECS
}

fn default_completed_peer_entry_ttl_secs() -> u64 {
    DEFAULT_COMPLETED_PEER_ENTRY_TTL_SECS
}

fn default_max_propagation_peers() -> u32 {
    DEFAULT_MAX_PROPAGATION_PEERS
}

fn default_storage_maintenance_interval_secs() -> u64 {
    DEFAULT_STORAGE_MAINTENANCE_INTERVAL_SECS
}

fn default_network_distance() -> u32 {
    1
}

fn default_peer_sync_strategy() -> u8 {
    2
}
