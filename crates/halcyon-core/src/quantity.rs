use crate::models::ResourceLimits;

const MAX_CPU_MILLICORES: u64 = 64_000;
const MAX_MEMORY_BYTES: u64 = 256 * 1024 * 1024 * 1024;

/// Parses a Kubernetes CPU quantity string (e.g. `"500m"`, `"2"`, `"1.5"`) into millicores.
pub fn parse_cpu_millicores(raw: &str) -> Result<u64, String> {
    let s = raw.trim();
    if s.is_empty() {
        return Err("CPU quantity must not be empty".to_string());
    }
    if s.starts_with('-') {
        return Err(format!("CPU quantity '{s}' must not be negative"));
    }

    if let Some(milli_str) = s.strip_suffix('m') {
        if milli_str.is_empty() || !milli_str.bytes().all(|b| b.is_ascii_digit()) {
            return Err(format!("invalid CPU millicore quantity '{s}'"));
        }
        let val: u64 = milli_str
            .parse()
            .map_err(|_| format!("CPU quantity '{s}' is out of range"))?;
        if val == 0 {
            return Err("CPU quantity must be greater than zero".to_string());
        }
        return Ok(val);
    }

    let cores: f64 = s
        .parse()
        .map_err(|_| format!("invalid CPU quantity '{s}'"))?;
    if !cores.is_finite() || cores <= 0.0 {
        return Err(format!("CPU quantity '{s}' must be positive"));
    }
    let millis = (cores * 1000.0).round();
    if millis < 1.0 || millis > (u64::MAX as f64) {
        return Err(format!("CPU quantity '{s}' is out of range"));
    }
    #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
    let out = millis as u64;
    Ok(out)
}

/// Parses a Kubernetes memory quantity string (e.g. `"512Mi"`, `"4Gi"`, `"1073741824"`) into bytes.
pub fn parse_memory_bytes(raw: &str) -> Result<u64, String> {
    let s = raw.trim();
    if s.is_empty() {
        return Err("memory quantity must not be empty".to_string());
    }
    if s.starts_with('-') {
        return Err(format!("memory quantity '{s}' must not be negative"));
    }

    let suffixes: &[(&str, u64)] = &[
        ("Ki", 1024),
        ("Mi", 1024 * 1024),
        ("Gi", 1024 * 1024 * 1024),
        ("Ti", 1024 * 1024 * 1024 * 1024),
        ("Pi", 1024_u64.pow(5)),
        ("K", 1000),
        ("M", 1_000_000),
        ("G", 1_000_000_000),
        ("T", 1_000_000_000_000),
    ];

    for (suffix, mult) in suffixes {
        if let Some(num_str) = s.strip_suffix(suffix) {
            if num_str.is_empty() {
                return Err(format!("invalid memory quantity '{s}'"));
            }
            if num_str.bytes().all(|b| b.is_ascii_digit()) {
                let n: u64 = num_str
                    .parse()
                    .map_err(|_| format!("memory quantity '{s}' is out of range"))?;
                if n == 0 {
                    return Err("memory quantity must be greater than zero".to_string());
                }
                return n
                    .checked_mul(*mult)
                    .ok_or_else(|| format!("memory quantity '{s}' overflows"));
            }
            let f: f64 = num_str
                .parse()
                .map_err(|_| format!("invalid memory quantity '{s}'"))?;
            if !f.is_finite() || f <= 0.0 {
                return Err(format!("memory quantity '{s}' must be positive"));
            }
            let scaled = (f * (*mult as f64)).round();
            if scaled < 1.0 || scaled > (u64::MAX as f64) {
                return Err(format!("memory quantity '{s}' overflows"));
            }
            #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
            return Ok(scaled as u64);
        }
    }

    if !s.bytes().all(|b| b.is_ascii_digit()) {
        return Err(format!("invalid memory quantity '{s}'"));
    }
    let bytes: u64 = s
        .parse()
        .map_err(|_| format!("memory quantity '{s}' is out of range"))?;
    if bytes == 0 {
        return Err("memory quantity must be greater than zero".to_string());
    }
    Ok(bytes)
}

/// Validates Kubernetes CPU/memory requests and limits, ordering, and upper caps.
pub fn validate_resource_limits(limits: &ResourceLimits) -> Result<(), String> {
    let cpu_req =
        parse_cpu_millicores(&limits.cpu_request).map_err(|e| format!("cpuRequest: {e}"))?;
    let cpu_lim = parse_cpu_millicores(&limits.cpu_limit).map_err(|e| format!("cpuLimit: {e}"))?;
    if cpu_lim > MAX_CPU_MILLICORES {
        return Err(format!(
            "cpuLimit '{}' exceeds maximum 64000m (64 cores)",
            limits.cpu_limit
        ));
    }
    if cpu_req > cpu_lim {
        return Err(format!(
            "cpuRequest ({}) must not exceed cpuLimit ({})",
            limits.cpu_request, limits.cpu_limit
        ));
    }

    let mem_req =
        parse_memory_bytes(&limits.memory_request).map_err(|e| format!("memoryRequest: {e}"))?;
    let mem_lim =
        parse_memory_bytes(&limits.memory_limit).map_err(|e| format!("memoryLimit: {e}"))?;
    if mem_lim > MAX_MEMORY_BYTES {
        return Err(format!(
            "memoryLimit '{}' exceeds maximum 256Gi",
            limits.memory_limit
        ));
    }
    if mem_req > mem_lim {
        return Err(format!(
            "memoryRequest ({}) must not exceed memoryLimit ({})",
            limits.memory_request, limits.memory_limit
        ));
    }
    Ok(())
}

/// Converts a Kubernetes memory quantity string into mebibytes (minimum 128 MiB if tiny).
pub fn memory_to_mib(raw: &str) -> Option<u64> {
    parse_memory_bytes(raw)
        .ok()
        .map(|bytes| (bytes / (1024 * 1024)).max(1))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_cpu_quantities() {
        assert_eq!(parse_cpu_millicores("500m").unwrap(), 500);
        assert_eq!(parse_cpu_millicores("2").unwrap(), 2000);
        assert_eq!(parse_cpu_millicores("1.5").unwrap(), 1500);
        assert!(parse_cpu_millicores("0").is_err());
        assert!(parse_cpu_millicores("-1").is_err());
        assert!(parse_cpu_millicores("abc").is_err());
    }

    #[test]
    fn parses_memory_quantities() {
        assert_eq!(parse_memory_bytes("1024Ki").unwrap(), 1024 * 1024);
        assert_eq!(parse_memory_bytes("512Mi").unwrap(), 512 * 1024 * 1024);
        assert_eq!(parse_memory_bytes("4Gi").unwrap(), 4 * 1024 * 1024 * 1024);
        assert_eq!(parse_memory_bytes("1G").unwrap(), 1_000_000_000);
        assert_eq!(parse_memory_bytes("65536").unwrap(), 65536);
        assert!(parse_memory_bytes("0Mi").is_err());
        assert!(parse_memory_bytes("-2Gi").is_err());
        assert!(parse_memory_bytes("bad").is_err());
    }

    #[test]
    fn validates_resource_limits_ordering_and_caps() {
        let valid = ResourceLimits::default();
        assert!(validate_resource_limits(&valid).is_ok());

        let inverted_cpu = ResourceLimits {
            cpu_request: "5000m".to_string(),
            cpu_limit: "4000m".to_string(),
            ..ResourceLimits::default()
        };
        assert!(validate_resource_limits(&inverted_cpu).is_err());

        let inverted_mem = ResourceLimits {
            memory_request: "8Gi".to_string(),
            memory_limit: "4Gi".to_string(),
            ..ResourceLimits::default()
        };
        assert!(validate_resource_limits(&inverted_mem).is_err());

        let too_large = ResourceLimits {
            memory_limit: "512Gi".to_string(),
            ..ResourceLimits::default()
        };
        assert!(validate_resource_limits(&too_large).is_err());
    }
}
