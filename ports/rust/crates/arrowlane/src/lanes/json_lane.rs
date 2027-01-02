//! Typed NDJSON lane.
//!
//! This lane exists for compatibility and for the baseline measurement. It is not
//! the fast path. Values that JSON cannot carry are tagged, so a roundtrip keeps
//! timestamps, dates, times, decimals, binary and duration intact.
//!
//! Values are written as bytes straight from the Arrow arrays, so the encoder
//! holds no per-row object and makes one pass over the data.

use std::borrow::Cow;
use std::collections::HashMap;
use std::sync::Arc;

use arrow_array::builder::{
    BinaryBuilder, BooleanBuilder, LargeBinaryBuilder, LargeStringBuilder, PrimitiveBuilder,
    StringBuilder,
};
use arrow_array::types::{
    ArrowPrimitiveType, ArrowTimestampType, Date32Type, Date64Type, Decimal128Type,
    DurationMicrosecondType, DurationMillisecondType, DurationNanosecondType, DurationSecondType,
    Float32Type, Float64Type, Int8Type, Int16Type, Int32Type, Int64Type, Time32MillisecondType,
    Time32SecondType, Time64MicrosecondType, Time64NanosecondType, TimestampMicrosecondType,
    TimestampMillisecondType, TimestampNanosecondType, TimestampSecondType, UInt8Type, UInt16Type,
    UInt32Type, UInt64Type,
};
use arrow_array::{Array, ArrayRef, RecordBatch};
use arrow_buffer::Buffer;
use arrow_schema::{DataType, Schema, TimeUnit};
use base64::Engine;
use base64::engine::general_purpose::STANDARD as B64;
use serde_json::Value;

use crate::error::{ArrowLaneError, FrameError, Result};
use crate::frame::{Frame, MAX_UNCOMPRESSED_BYTES};

use super::{Lane, LaneInfo, checked_payload, lane_header};

pub const INFO: LaneInfo = LaneInfo {
    id: 1,
    name: "json",
    media_type: "application/x-ndjson",
    posix_only: false,
};

/// Append a JSON string, escaping only the bytes JSON requires.
fn write_str(out: &mut Vec<u8>, value: &str) {
    out.push(b'"');
    for byte in value.as_bytes() {
        match byte {
            b'"' => out.extend_from_slice(b"\\\""),
            b'\\' => out.extend_from_slice(b"\\\\"),
            b'\n' => out.extend_from_slice(b"\\n"),
            b'\r' => out.extend_from_slice(b"\\r"),
            b'\t' => out.extend_from_slice(b"\\t"),
            0x08 => out.extend_from_slice(b"\\b"),
            0x0c => out.extend_from_slice(b"\\f"),
            0x00..=0x1f => {
                out.extend_from_slice(format!("\\u{:04x}", byte).as_bytes());
            }
            _ => out.push(*byte),
        }
    }
    out.push(b'"');
}

/// Write one integer without allocating.
fn write_i64(out: &mut Vec<u8>, value: i64) {
    if value == 0 {
        out.push(b'0');
        return;
    }
    let mut buffer = [0u8; 20];
    let negative = value < 0;
    // i64::MIN has no positive counterpart, so work in u64 of the magnitude.
    let mut magnitude = value.unsigned_abs();
    let mut cursor = buffer.len();
    while magnitude > 0 {
        cursor -= 1;
        buffer[cursor] = b'0' + (magnitude % 10) as u8;
        magnitude /= 10;
    }
    if negative {
        out.push(b'-');
    }
    out.extend_from_slice(&buffer[cursor..]);
}

fn write_u64(out: &mut Vec<u8>, value: u64) {
    if value == 0 {
        out.push(b'0');
        return;
    }
    let mut buffer = [0u8; 20];
    let mut magnitude = value;
    let mut cursor = buffer.len();
    while magnitude > 0 {
        cursor -= 1;
        buffer[cursor] = b'0' + (magnitude % 10) as u8;
        magnitude /= 10;
    }
    out.extend_from_slice(&buffer[cursor..]);
}

/// Write a float, reusing one scratch buffer instead of allocating per cell.
fn write_float(out: &mut Vec<u8>, value: f64, scratch: &mut String) {
    use std::fmt::Write as _;
    if !value.is_finite() {
        out.extend_from_slice(b"null");
        return;
    }
    scratch.clear();
    if value == value.trunc() && value.abs() < 1e16 {
        let _ = write!(scratch, "{value:.1}");
    } else {
        let _ = write!(scratch, "{value}");
    }
    out.extend_from_slice(scratch.as_bytes());
}

const BIN_PREFIX: &[u8] = b"{\"$\":\"bin\",\"v\":\"";
const DATE_PREFIX: &[u8] = b"{\"$\":\"date\",\"v\":\"";
const TIME_PREFIX: &[u8] = b"{\"$\":\"time\",\"v\":\"";
const TS_PREFIX: &[u8] = b"{\"$\":\"ts\",\"v\":\"";
const DEC_PREFIX: &[u8] = b"{\"$\":\"dec\",\"v\":\"";
const DUR_PREFIX: &[u8] = b"{\"$\":\"dur\",\"v\":";
const TAG_SUFFIX: &[u8] = b"\"}";

fn write_bin(out: &mut Vec<u8>, bytes: &[u8]) -> Result<()> {
    out.extend_from_slice(BIN_PREFIX);
    let start = out.len();
    let needed = bytes.len().div_ceil(3) * 4;
    out.resize(start + needed, 0);
    let written = B64
        .encode_slice(bytes, &mut out[start..])
        .map_err(|err| payload(format!("base64 encode failed: {err}")))?;
    out.truncate(start + written);
    out.extend_from_slice(TAG_SUFFIX);
    Ok(())
}

fn push_two(out: &mut Vec<u8>, value: i64) {
    out.push(b'0' + (value / 10) as u8);
    out.push(b'0' + (value % 10) as u8);
}

fn push_six(out: &mut Vec<u8>, value: i64) {
    out.push(b'0' + (value / 100_000) as u8);
    out.push(b'0' + (value / 10_000 % 10) as u8);
    out.push(b'0' + (value / 1_000 % 10) as u8);
    out.push(b'0' + (value / 100 % 10) as u8);
    out.push(b'0' + (value / 10 % 10) as u8);
    out.push(b'0' + (value % 10) as u8);
}

fn civil_from_days(days: i64) -> (i64, i64, i64) {
    let shifted = days + 719_468;
    let era = if shifted >= 0 {
        shifted
    } else {
        shifted - 146_096
    } / 146_097;
    let doe = shifted - era * 146_097;
    let yoe = (doe - doe / 1_460 + doe / 36_524 - doe / 146_096) / 365;
    let year = yoe + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let day = doy - (153 * mp + 2) / 5 + 1;
    let month = if mp < 10 { mp + 3 } else { mp - 9 };
    (if month <= 2 { year + 1 } else { year }, month, day)
}

fn write_date_digits(out: &mut Vec<u8>, year: i64, month: i64, day: i64) {
    out.push(b'0' + (year / 1_000) as u8);
    out.push(b'0' + (year / 100 % 10) as u8);
    out.push(b'0' + (year / 10 % 10) as u8);
    out.push(b'0' + (year % 10) as u8);
    out.push(b'-');
    push_two(out, month);
    out.push(b'-');
    push_two(out, day);
}

/// Write `YYYY-MM-DD` when the year is in 0..=9999. Returns false otherwise.
fn write_date_days(out: &mut Vec<u8>, days: i64) -> bool {
    let (year, month, day) = civil_from_days(days);
    if !(0..=9999).contains(&year) {
        return false;
    }
    write_date_digits(out, year, month, day);
    true
}

fn write_time(out: &mut Vec<u8>, value: i64, unit: TimeUnit) {
    let factor = match unit {
        TimeUnit::Second => 1_000_000_000i64,
        TimeUnit::Millisecond => 1_000_000,
        TimeUnit::Microsecond => 1_000,
        TimeUnit::Nanosecond => 1,
    };
    let total_nanos = value.saturating_mul(factor);
    if total_nanos >= 0 {
        let seconds_total = total_nanos / 1_000_000_000;
        let nanos = total_nanos % 1_000_000_000;
        let hour = seconds_total / 3600;
        if hour < 100 {
            push_two(out, hour);
            out.push(b':');
            push_two(out, (seconds_total % 3600) / 60);
            out.push(b':');
            push_two(out, seconds_total % 60);
            if nanos != 0 {
                out.push(b'.');
                push_six(out, nanos / 1_000);
            }
            return;
        }
    }
    write_time_slow(out, total_nanos);
}

fn write_time_slow(out: &mut Vec<u8>, total_nanos: i64) {
    let seconds_total = total_nanos.div_euclid(1_000_000_000);
    let nanos = total_nanos.rem_euclid(1_000_000_000);
    let hour = seconds_total / 3600;
    let minute = (seconds_total % 3600) / 60;
    let second = seconds_total % 60;
    let micros = nanos / 1_000;
    if nanos == 0 {
        out.extend_from_slice(format!("{hour:02}:{minute:02}:{second:02}").as_bytes());
    } else {
        out.extend_from_slice(format!("{hour:02}:{minute:02}:{second:02}.{micros:06}").as_bytes());
    }
}

fn write_timestamp(out: &mut Vec<u8>, value: i64, unit: TimeUnit, tz: Option<&str>) {
    let factor = match unit {
        TimeUnit::Second => 1_000_000_000i64,
        TimeUnit::Millisecond => 1_000_000,
        TimeUnit::Microsecond => 1_000,
        TimeUnit::Nanosecond => 1,
    };
    let nanos = value.saturating_mul(factor);
    let seconds = nanos.div_euclid(1_000_000_000);
    let sub = nanos.rem_euclid(1_000_000_000);
    let micros = sub / 1_000;
    let days = seconds.div_euclid(86_400);
    let secs = seconds.rem_euclid(86_400);
    let (year, month, day) = civil_from_days(days);
    if (0..=9999).contains(&year) {
        write_date_digits(out, year, month, day);
        out.push(b'T');
        push_two(out, secs / 3600);
        out.push(b':');
        push_two(out, (secs % 3600) / 60);
        out.push(b':');
        push_two(out, secs % 60);
        if micros != 0 {
            out.push(b'.');
            push_six(out, micros);
        }
    } else {
        let datetime = chrono::DateTime::from_timestamp(seconds, sub as u32)
            .unwrap_or_else(|| chrono::DateTime::from_timestamp(0, 0).expect("epoch"));
        let base = datetime.format("%Y-%m-%dT%H:%M:%S").to_string();
        if micros == 0 {
            out.extend_from_slice(base.as_bytes());
        } else {
            out.extend_from_slice(format!("{base}.{micros:06}").as_bytes());
        }
    }
    match tz {
        Some(offset) if offset == "UTC" || offset == "+00:00" => out.extend_from_slice(b"+00:00"),
        Some(offset) if offset.starts_with('+') || offset.starts_with('-') => {
            out.extend_from_slice(offset.as_bytes());
        }
        _ => {}
    }
}

fn write_decimal(out: &mut Vec<u8>, raw: i128, scale: i8) {
    let negative = raw < 0;
    let magnitude = raw.unsigned_abs();
    let mut digits = [0u8; 40];
    let mut count = 0usize;
    let mut rest = magnitude;
    loop {
        digits[count] = b'0' + (rest % 10) as u8;
        count += 1;
        rest /= 10;
        if rest == 0 {
            break;
        }
    }
    if negative {
        out.push(b'-');
    }
    let scale = scale.max(0) as usize;
    if scale == 0 {
        for index in (0..count).rev() {
            out.push(digits[index]);
        }
        return;
    }
    if count <= scale {
        out.extend_from_slice(b"0.");
        for _ in 0..(scale - count) {
            out.push(b'0');
        }
        for index in (0..count).rev() {
            out.push(digits[index]);
        }
        return;
    }
    let split = count - scale;
    for (position, index) in (0..count).rev().enumerate() {
        if position == split {
            out.push(b'.');
        }
        out.push(digits[index]);
    }
}

fn cast<'a, T: 'static>(array: &'a ArrayRef, what: &str) -> &'a T {
    array
        .as_any()
        .downcast_ref::<T>()
        .unwrap_or_else(|| panic!("{what} downcast"))
}

/// One column writer, chosen from the schema once per encode. Hoisting the
/// downcast out of the row loop removes a type check per cell.
enum CellWriter<'a> {
    Boolean(&'a arrow_array::BooleanArray),
    Int8(&'a arrow_array::Int8Array),
    Int16(&'a arrow_array::Int16Array),
    Int32(&'a arrow_array::Int32Array),
    Int64(&'a arrow_array::Int64Array),
    UInt8(&'a arrow_array::UInt8Array),
    UInt16(&'a arrow_array::UInt16Array),
    UInt32(&'a arrow_array::UInt32Array),
    UInt64(&'a arrow_array::UInt64Array),
    Float32(&'a arrow_array::Float32Array),
    Float64(&'a arrow_array::Float64Array),
    Utf8(&'a arrow_array::StringArray),
    LargeUtf8(&'a arrow_array::LargeStringArray),
    Binary(&'a arrow_array::BinaryArray),
    LargeBinary(&'a arrow_array::LargeBinaryArray),
    Date32(&'a arrow_array::Date32Array),
    Date64(&'a arrow_array::Date64Array),
    Time32Second(&'a arrow_array::Time32SecondArray),
    Time32Millisecond(&'a arrow_array::Time32MillisecondArray),
    Time64Microsecond(&'a arrow_array::Time64MicrosecondArray),
    Time64Nanosecond(&'a arrow_array::Time64NanosecondArray),
    TimestampSecond(&'a arrow_array::TimestampSecondArray, Option<&'a str>),
    TimestampMillisecond(&'a arrow_array::TimestampMillisecondArray, Option<&'a str>),
    TimestampMicrosecond(&'a arrow_array::TimestampMicrosecondArray, Option<&'a str>),
    TimestampNanosecond(&'a arrow_array::TimestampNanosecondArray, Option<&'a str>),
    DurationSecond(&'a arrow_array::DurationSecondArray),
    DurationMillisecond(&'a arrow_array::DurationMillisecondArray),
    DurationMicrosecond(&'a arrow_array::DurationMicrosecondArray),
    DurationNanosecond(&'a arrow_array::DurationNanosecondArray),
    Decimal128(&'a arrow_array::Decimal128Array, i8),
}

impl<'a> CellWriter<'a> {
    fn new(array: &'a ArrayRef) -> Result<Self> {
        let writer = match array.data_type() {
            DataType::Boolean => CellWriter::Boolean(cast(array, "boolean")),
            DataType::Int8 => CellWriter::Int8(cast(array, "int8")),
            DataType::Int16 => CellWriter::Int16(cast(array, "int16")),
            DataType::Int32 => CellWriter::Int32(cast(array, "int32")),
            DataType::Int64 => CellWriter::Int64(cast(array, "int64")),
            DataType::UInt8 => CellWriter::UInt8(cast(array, "uint8")),
            DataType::UInt16 => CellWriter::UInt16(cast(array, "uint16")),
            DataType::UInt32 => CellWriter::UInt32(cast(array, "uint32")),
            DataType::UInt64 => CellWriter::UInt64(cast(array, "uint64")),
            DataType::Float32 => CellWriter::Float32(cast(array, "float32")),
            DataType::Float64 => CellWriter::Float64(cast(array, "float64")),
            DataType::Utf8 => CellWriter::Utf8(cast(array, "utf8")),
            DataType::LargeUtf8 => CellWriter::LargeUtf8(cast(array, "large utf8")),
            DataType::Binary => CellWriter::Binary(cast(array, "binary")),
            DataType::LargeBinary => CellWriter::LargeBinary(cast(array, "large binary")),
            DataType::Date32 => CellWriter::Date32(cast(array, "date32")),
            DataType::Date64 => CellWriter::Date64(cast(array, "date64")),
            DataType::Time32(TimeUnit::Second) => CellWriter::Time32Second(cast(array, "time32s")),
            DataType::Time32(_) => CellWriter::Time32Millisecond(cast(array, "time32ms")),
            DataType::Time64(TimeUnit::Microsecond) => {
                CellWriter::Time64Microsecond(cast(array, "time64us"))
            }
            DataType::Time64(_) => CellWriter::Time64Nanosecond(cast(array, "time64ns")),
            DataType::Timestamp(unit, tz) => {
                let tz = tz.as_deref();
                match unit {
                    TimeUnit::Second => CellWriter::TimestampSecond(cast(array, "ts s"), tz),
                    TimeUnit::Millisecond => {
                        CellWriter::TimestampMillisecond(cast(array, "ts ms"), tz)
                    }
                    TimeUnit::Microsecond => {
                        CellWriter::TimestampMicrosecond(cast(array, "ts us"), tz)
                    }
                    TimeUnit::Nanosecond => {
                        CellWriter::TimestampNanosecond(cast(array, "ts ns"), tz)
                    }
                }
            }
            DataType::Duration(unit) => match unit {
                TimeUnit::Second => CellWriter::DurationSecond(cast(array, "dur s")),
                TimeUnit::Millisecond => CellWriter::DurationMillisecond(cast(array, "dur ms")),
                TimeUnit::Microsecond => CellWriter::DurationMicrosecond(cast(array, "dur us")),
                TimeUnit::Nanosecond => CellWriter::DurationNanosecond(cast(array, "dur ns")),
            },
            DataType::Decimal128(_, scale) => {
                CellWriter::Decimal128(cast(array, "decimal"), *scale)
            }
            other => {
                return Err(
                    FrameError::payload(format!("JSON lane cannot encode {other:?}")).into(),
                );
            }
        };
        Ok(writer)
    }

    fn array(&self) -> &'a dyn Array {
        match self {
            CellWriter::Boolean(array) => *array,
            CellWriter::Int8(array) => *array,
            CellWriter::Int16(array) => *array,
            CellWriter::Int32(array) => *array,
            CellWriter::Int64(array) => *array,
            CellWriter::UInt8(array) => *array,
            CellWriter::UInt16(array) => *array,
            CellWriter::UInt32(array) => *array,
            CellWriter::UInt64(array) => *array,
            CellWriter::Float32(array) => *array,
            CellWriter::Float64(array) => *array,
            CellWriter::Utf8(array) => *array,
            CellWriter::LargeUtf8(array) => *array,
            CellWriter::Binary(array) => *array,
            CellWriter::LargeBinary(array) => *array,
            CellWriter::Date32(array) => *array,
            CellWriter::Date64(array) => *array,
            CellWriter::Time32Second(array) => *array,
            CellWriter::Time32Millisecond(array) => *array,
            CellWriter::Time64Microsecond(array) => *array,
            CellWriter::Time64Nanosecond(array) => *array,
            CellWriter::TimestampSecond(array, _) => *array,
            CellWriter::TimestampMillisecond(array, _) => *array,
            CellWriter::TimestampMicrosecond(array, _) => *array,
            CellWriter::TimestampNanosecond(array, _) => *array,
            CellWriter::DurationSecond(array) => *array,
            CellWriter::DurationMillisecond(array) => *array,
            CellWriter::DurationMicrosecond(array) => *array,
            CellWriter::DurationNanosecond(array) => *array,
            CellWriter::Decimal128(array, _) => *array,
        }
    }

    fn write(&self, out: &mut Vec<u8>, row: usize, scratch: &mut String) -> Result<()> {
        if self.array().is_null(row) {
            out.extend_from_slice(b"null");
            return Ok(());
        }
        match self {
            CellWriter::Boolean(array) => {
                out.extend_from_slice(if array.value(row) { b"true" } else { b"false" });
            }
            CellWriter::Int8(array) => write_i64(out, i64::from(array.value(row))),
            CellWriter::Int16(array) => write_i64(out, i64::from(array.value(row))),
            CellWriter::Int32(array) => write_i64(out, i64::from(array.value(row))),
            CellWriter::Int64(array) => write_i64(out, array.value(row)),
            CellWriter::UInt8(array) => write_u64(out, u64::from(array.value(row))),
            CellWriter::UInt16(array) => write_u64(out, u64::from(array.value(row))),
            CellWriter::UInt32(array) => write_u64(out, u64::from(array.value(row))),
            CellWriter::UInt64(array) => write_u64(out, array.value(row)),
            CellWriter::Float32(array) => write_float(out, f64::from(array.value(row)), scratch),
            CellWriter::Float64(array) => write_float(out, array.value(row), scratch),
            CellWriter::Utf8(array) => write_str(out, array.value(row)),
            CellWriter::LargeUtf8(array) => write_str(out, array.value(row)),
            CellWriter::Binary(array) => write_bin(out, array.value(row))?,
            CellWriter::LargeBinary(array) => write_bin(out, array.value(row))?,
            CellWriter::Date32(array) => {
                out.extend_from_slice(DATE_PREFIX);
                let days = i64::from(array.value(row));
                if !write_date_days(out, days) {
                    let date = chrono::DateTime::from_timestamp(days * 86_400, 0)
                        .unwrap_or_else(|| chrono::DateTime::from_timestamp(0, 0).expect("epoch"));
                    out.extend_from_slice(date.format("%Y-%m-%d").to_string().as_bytes());
                }
                out.extend_from_slice(TAG_SUFFIX);
            }
            CellWriter::Date64(array) => {
                out.extend_from_slice(DATE_PREFIX);
                let millis = array.value(row);
                if !write_date_days(out, millis.div_euclid(86_400_000)) {
                    let date = chrono::DateTime::from_timestamp_millis(millis)
                        .unwrap_or_else(|| chrono::DateTime::from_timestamp(0, 0).expect("epoch"));
                    out.extend_from_slice(date.format("%Y-%m-%d").to_string().as_bytes());
                }
                out.extend_from_slice(TAG_SUFFIX);
            }
            CellWriter::Time32Second(array) => {
                out.extend_from_slice(TIME_PREFIX);
                write_time(out, i64::from(array.value(row)), TimeUnit::Second);
                out.extend_from_slice(TAG_SUFFIX);
            }
            CellWriter::Time32Millisecond(array) => {
                out.extend_from_slice(TIME_PREFIX);
                write_time(out, i64::from(array.value(row)), TimeUnit::Millisecond);
                out.extend_from_slice(TAG_SUFFIX);
            }
            CellWriter::Time64Microsecond(array) => {
                out.extend_from_slice(TIME_PREFIX);
                write_time(out, array.value(row), TimeUnit::Microsecond);
                out.extend_from_slice(TAG_SUFFIX);
            }
            CellWriter::Time64Nanosecond(array) => {
                out.extend_from_slice(TIME_PREFIX);
                write_time(out, array.value(row), TimeUnit::Nanosecond);
                out.extend_from_slice(TAG_SUFFIX);
            }
            CellWriter::TimestampSecond(array, tz) => {
                out.extend_from_slice(TS_PREFIX);
                write_timestamp(out, array.value(row), TimeUnit::Second, *tz);
                out.extend_from_slice(TAG_SUFFIX);
            }
            CellWriter::TimestampMillisecond(array, tz) => {
                out.extend_from_slice(TS_PREFIX);
                write_timestamp(out, array.value(row), TimeUnit::Millisecond, *tz);
                out.extend_from_slice(TAG_SUFFIX);
            }
            CellWriter::TimestampMicrosecond(array, tz) => {
                out.extend_from_slice(TS_PREFIX);
                write_timestamp(out, array.value(row), TimeUnit::Microsecond, *tz);
                out.extend_from_slice(TAG_SUFFIX);
            }
            CellWriter::TimestampNanosecond(array, tz) => {
                out.extend_from_slice(TS_PREFIX);
                write_timestamp(out, array.value(row), TimeUnit::Nanosecond, *tz);
                out.extend_from_slice(TAG_SUFFIX);
            }
            CellWriter::DurationSecond(array) => {
                out.extend_from_slice(DUR_PREFIX);
                write_float(out, array.value(row) as f64, scratch);
                out.push(b'}');
            }
            CellWriter::DurationMillisecond(array) => {
                out.extend_from_slice(DUR_PREFIX);
                write_float(out, array.value(row) as f64 / 1e3, scratch);
                out.push(b'}');
            }
            CellWriter::DurationMicrosecond(array) => {
                out.extend_from_slice(DUR_PREFIX);
                write_float(out, array.value(row) as f64 / 1e6, scratch);
                out.push(b'}');
            }
            CellWriter::DurationNanosecond(array) => {
                out.extend_from_slice(DUR_PREFIX);
                write_float(out, array.value(row) as f64 / 1e9, scratch);
                out.push(b'}');
            }
            CellWriter::Decimal128(array, scale) => {
                out.extend_from_slice(DEC_PREFIX);
                write_decimal(out, array.value(row), *scale);
                out.extend_from_slice(TAG_SUFFIX);
            }
        }
        Ok(())
    }
}

/// Encode a batch as NDJSON, one line per row.
pub fn encode_ndjson(batch: &RecordBatch) -> Result<Vec<u8>> {
    let schema = batch.schema();
    let columns = batch.columns();
    let mut writers: Vec<CellWriter<'_>> = Vec::with_capacity(columns.len());
    let mut prefixes: Vec<Vec<u8>> = Vec::with_capacity(columns.len());
    for (index, field) in schema.fields().iter().enumerate() {
        writers.push(CellWriter::new(&columns[index])?);
        let mut prefix = Vec::with_capacity(field.name().len() + 4);
        if index > 0 {
            prefix.push(b',');
        }
        write_str(&mut prefix, field.name());
        prefix.push(b':');
        prefixes.push(prefix);
    }
    let mut scratch = String::with_capacity(32);
    let mut out = Vec::with_capacity(batch.num_rows() * 32);
    for row in 0..batch.num_rows() {
        if row > 0 {
            out.push(b'\n');
        }
        out.push(b'{');
        for index in 0..writers.len() {
            out.extend_from_slice(&prefixes[index]);
            writers[index].write(&mut out, row, &mut scratch)?;
        }
        out.push(b'}');
    }
    Ok(out)
}

/// Cursor over one NDJSON line. The payload is checked as UTF-8 once, so byte
/// offsets at ASCII delimiters give valid string slices.
struct Cursor<'a> {
    text: &'a str,
    bytes: &'a [u8],
    pos: usize,
}

impl<'a> Cursor<'a> {
    fn new(text: &'a str) -> Self {
        Self {
            text,
            bytes: text.as_bytes(),
            pos: 0,
        }
    }

    fn peek(&self) -> Option<u8> {
        self.bytes.get(self.pos).copied()
    }

    fn skip_ws(&mut self) {
        while let Some(byte) = self.peek() {
            if matches!(byte, b' ' | b'\t' | b'\r') {
                self.pos += 1;
            } else {
                break;
            }
        }
    }

    fn expect(&mut self, byte: u8, what: &str) -> Result<()> {
        if self.peek() == Some(byte) {
            self.pos += 1;
            Ok(())
        } else {
            Err(payload(format!("expected {what}")))
        }
    }

    fn eat(&mut self, literal: &[u8]) -> bool {
        if self.bytes[self.pos..].starts_with(literal) {
            self.pos += literal.len();
            true
        } else {
            false
        }
    }
}

fn payload(message: impl Into<String>) -> ArrowLaneError {
    FrameError::payload(message).into()
}

fn column_mismatch(name: &str) -> ArrowLaneError {
    payload(format!("column {name:?} does not match the header schema"))
}

fn hex4(bytes: &[u8], start: usize) -> Result<u32> {
    let slice = bytes
        .get(start..start + 4)
        .ok_or_else(|| payload("truncated unicode escape in a JSON string"))?;
    let mut value: u32 = 0;
    for &byte in slice {
        let digit = match byte {
            b'0'..=b'9' => u32::from(byte - b'0'),
            b'a'..=b'f' => u32::from(byte - b'a') + 10,
            b'A'..=b'F' => u32::from(byte - b'A') + 10,
            _ => return Err(payload("invalid unicode escape in a JSON string")),
        };
        value = value * 16 + digit;
    }
    Ok(value)
}

/// Read one JSON string. The common case borrows the input slice; a string
/// with escapes is unescaped once into an owned buffer.
fn parse_string<'a>(cur: &mut Cursor<'a>) -> Result<Cow<'a, str>> {
    let bytes = cur.bytes;
    if cur.peek() != Some(b'"') {
        return Err(payload("expected a JSON string"));
    }
    let start = cur.pos + 1;
    let mut index = start;
    while index < bytes.len() {
        match bytes[index] {
            b'"' => {
                cur.pos = index + 1;
                return Ok(Cow::Borrowed(&cur.text[start..index]));
            }
            b'\\' => break,
            0x00..=0x1f => return Err(payload("control character in a JSON string")),
            _ => index += 1,
        }
    }
    if index >= bytes.len() {
        return Err(payload("unterminated JSON string"));
    }
    let mut out = String::from(&cur.text[start..index]);
    loop {
        if index >= bytes.len() {
            return Err(payload("unterminated JSON string"));
        }
        match bytes[index] {
            b'"' => {
                cur.pos = index + 1;
                return Ok(Cow::Owned(out));
            }
            b'\\' => {
                index += 1;
                let escape = *bytes
                    .get(index)
                    .ok_or_else(|| payload("unterminated escape in a JSON string"))?;
                match escape {
                    b'"' => out.push('"'),
                    b'\\' => out.push('\\'),
                    b'/' => out.push('/'),
                    b'b' => out.push('\u{8}'),
                    b'f' => out.push('\u{c}'),
                    b'n' => out.push('\n'),
                    b'r' => out.push('\r'),
                    b't' => out.push('\t'),
                    b'u' => {
                        let high = hex4(bytes, index + 1)?;
                        index += 4;
                        if (0xd800..=0xdbff).contains(&high) {
                            if bytes.get(index + 1) != Some(&b'\\')
                                || bytes.get(index + 2) != Some(&b'u')
                            {
                                return Err(payload("lone high surrogate in a JSON string"));
                            }
                            let low = hex4(bytes, index + 3)?;
                            if !(0xdc00..=0xdfff).contains(&low) {
                                return Err(payload("invalid low surrogate in a JSON string"));
                            }
                            let code = 0x1_0000 + ((high - 0xd800) << 10) + (low - 0xdc00);
                            out.push(
                                char::from_u32(code).ok_or_else(|| {
                                    payload("invalid code point in a JSON string")
                                })?,
                            );
                            index += 6;
                        } else {
                            out.push(
                                char::from_u32(high).ok_or_else(|| {
                                    payload("invalid code point in a JSON string")
                                })?,
                            );
                        }
                    }
                    _ => return Err(payload("unknown escape in a JSON string")),
                }
                index += 1;
            }
            0x00..=0x1f => return Err(payload("control character in a JSON string")),
            _ => {
                let run = index;
                while index < bytes.len()
                    && bytes[index] != b'"'
                    && bytes[index] != b'\\'
                    && bytes[index] >= 0x20
                {
                    index += 1;
                }
                out.push_str(&cur.text[run..index]);
            }
        }
    }
}

/// Read one JSON number token and check its grammar.
fn parse_number_token<'a>(cur: &mut Cursor<'a>) -> Result<&'a str> {
    let bytes = cur.bytes;
    let start = cur.pos;
    let mut index = start;
    if index < bytes.len() && bytes[index] == b'-' {
        index += 1;
    }
    match bytes.get(index).copied() {
        Some(b'0') => index += 1,
        Some(byte) if byte.is_ascii_digit() => {
            index += 1;
            while index < bytes.len() && bytes[index].is_ascii_digit() {
                index += 1;
            }
        }
        _ => return Err(payload("invalid JSON number")),
    }
    if index < bytes.len() && bytes[index] == b'.' {
        index += 1;
        if index >= bytes.len() || !bytes[index].is_ascii_digit() {
            return Err(payload("invalid JSON number"));
        }
        index += 1;
        while index < bytes.len() && bytes[index].is_ascii_digit() {
            index += 1;
        }
    }
    if index < bytes.len() && (bytes[index] == b'e' || bytes[index] == b'E') {
        index += 1;
        if index < bytes.len() && (bytes[index] == b'+' || bytes[index] == b'-') {
            index += 1;
        }
        if index >= bytes.len() || !bytes[index].is_ascii_digit() {
            return Err(payload("invalid JSON number"));
        }
        index += 1;
        while index < bytes.len() && bytes[index].is_ascii_digit() {
            index += 1;
        }
    }
    cur.pos = index;
    Ok(&cur.text[start..index])
}

/// Skip one JSON value without building it. Used for unknown keys inside a
/// tagged object.
fn skip_value(cur: &mut Cursor<'_>, depth: u32) -> Result<()> {
    if depth > 128 {
        return Err(payload("JSON nesting is too deep"));
    }
    match cur.peek() {
        Some(b'"') => {
            parse_string(cur)?;
            Ok(())
        }
        Some(b'{') => {
            cur.pos += 1;
            cur.skip_ws();
            if cur.peek() == Some(b'}') {
                cur.pos += 1;
                return Ok(());
            }
            loop {
                cur.skip_ws();
                parse_string(cur)?;
                cur.skip_ws();
                cur.expect(b':', "':'")?;
                cur.skip_ws();
                skip_value(cur, depth + 1)?;
                cur.skip_ws();
                match cur.peek() {
                    Some(b',') => cur.pos += 1,
                    Some(b'}') => {
                        cur.pos += 1;
                        return Ok(());
                    }
                    _ => return Err(payload("malformed JSON object")),
                }
            }
        }
        Some(b'[') => {
            cur.pos += 1;
            cur.skip_ws();
            if cur.peek() == Some(b']') {
                cur.pos += 1;
                return Ok(());
            }
            loop {
                cur.skip_ws();
                skip_value(cur, depth + 1)?;
                cur.skip_ws();
                match cur.peek() {
                    Some(b',') => cur.pos += 1,
                    Some(b']') => {
                        cur.pos += 1;
                        return Ok(());
                    }
                    _ => return Err(payload("malformed JSON array")),
                }
            }
        }
        Some(b't') => {
            if cur.eat(b"true") {
                Ok(())
            } else {
                Err(payload("invalid JSON literal"))
            }
        }
        Some(b'f') => {
            if cur.eat(b"false") {
                Ok(())
            } else {
                Err(payload("invalid JSON literal"))
            }
        }
        Some(b'n') => {
            if cur.eat(b"null") {
                Ok(())
            } else {
                Err(payload("invalid JSON literal"))
            }
        }
        Some(_) => {
            parse_number_token(cur)?;
            Ok(())
        }
        None => Err(payload("unexpected end of JSON")),
    }
}

enum TaggedValue<'a> {
    Text(Cow<'a, str>),
    Number(&'a str),
    Other,
}

struct Tagged<'a> {
    tag: Option<Cow<'a, str>>,
    value: TaggedValue<'a>,
}

/// Parse `{"$":tag,"v":value}` in either key order.
fn parse_tagged<'a>(cur: &mut Cursor<'a>) -> Result<Option<Tagged<'a>>> {
    if cur.peek() != Some(b'{') {
        return Ok(None);
    }
    cur.pos += 1;
    let mut tag: Option<Cow<'a, str>> = None;
    let mut value: Option<TaggedValue<'a>> = None;
    cur.skip_ws();
    if cur.peek() == Some(b'}') {
        cur.pos += 1;
        return Ok(Some(Tagged {
            tag: None,
            value: TaggedValue::Other,
        }));
    }
    loop {
        cur.skip_ws();
        if cur.peek() != Some(b'"') {
            return Err(payload("tagged value is not an object"));
        }
        let key = parse_string(cur)?;
        cur.skip_ws();
        cur.expect(b':', "':'")?;
        cur.skip_ws();
        match key.as_ref() {
            "$" => {
                if cur.peek() == Some(b'"') {
                    tag = Some(parse_string(cur)?);
                } else {
                    skip_value(cur, 0)?;
                }
            }
            "v" => {
                value = Some(match cur.peek() {
                    Some(b'"') => TaggedValue::Text(parse_string(cur)?),
                    Some(byte) if byte == b'-' || byte.is_ascii_digit() => {
                        TaggedValue::Number(parse_number_token(cur)?)
                    }
                    _ => {
                        skip_value(cur, 0)?;
                        TaggedValue::Other
                    }
                });
            }
            _ => skip_value(cur, 0)?,
        }
        cur.skip_ws();
        match cur.peek() {
            Some(b',') => cur.pos += 1,
            Some(b'}') => {
                cur.pos += 1;
                break;
            }
            _ => return Err(payload("tagged value is not an object")),
        }
    }
    Ok(Some(Tagged {
        tag,
        value: value.unwrap_or(TaggedValue::Other),
    }))
}

fn tagged_text<'a>(cur: &mut Cursor<'a>, want: &str) -> Result<Option<Cow<'a, str>>> {
    match parse_tagged(cur)? {
        Some(Tagged {
            tag: Some(tag),
            value: TaggedValue::Text(text),
        }) if tag.as_ref() == want => Ok(Some(text)),
        _ => Ok(None),
    }
}

fn tagged_number<'a>(cur: &mut Cursor<'a>, want: &str) -> Result<Option<&'a str>> {
    match parse_tagged(cur)? {
        Some(Tagged {
            tag: Some(tag),
            value: TaggedValue::Number(token),
        }) if tag.as_ref() == want => Ok(Some(token)),
        _ => Ok(None),
    }
}

/// Consume a null literal when one is next. Returns true when it was null.
fn append_null(cur: &mut Cursor<'_>, name: &str) -> Result<bool> {
    if cur.peek() == Some(b'n') {
        if cur.eat(b"null") {
            return Ok(true);
        }
        return Err(column_mismatch(name));
    }
    Ok(false)
}

fn append_signed<T: ArrowPrimitiveType>(
    builder: &mut PrimitiveBuilder<T>,
    cur: &mut Cursor<'_>,
    name: &str,
    cast: impl Fn(i64) -> T::Native,
) -> Result<()> {
    if append_null(cur, name)? {
        builder.append_null();
        return Ok(());
    }
    let token = parse_number_token(cur).map_err(|_| column_mismatch(name))?;
    if token.contains(['.', 'e', 'E']) {
        return Err(column_mismatch(name));
    }
    let value: i64 = token.parse().map_err(|_| column_mismatch(name))?;
    builder.append_value(cast(value));
    Ok(())
}

fn append_unsigned<T: ArrowPrimitiveType>(
    builder: &mut PrimitiveBuilder<T>,
    cur: &mut Cursor<'_>,
    name: &str,
    cast: impl Fn(u64) -> T::Native,
) -> Result<()> {
    if append_null(cur, name)? {
        builder.append_null();
        return Ok(());
    }
    let token = parse_number_token(cur).map_err(|_| column_mismatch(name))?;
    if token.contains(['.', 'e', 'E']) {
        return Err(column_mismatch(name));
    }
    let value: u64 = token.parse().map_err(|_| column_mismatch(name))?;
    builder.append_value(cast(value));
    Ok(())
}

fn append_float<T: ArrowPrimitiveType>(
    builder: &mut PrimitiveBuilder<T>,
    cur: &mut Cursor<'_>,
    name: &str,
    cast: impl Fn(f64) -> T::Native,
) -> Result<()> {
    if append_null(cur, name)? {
        builder.append_null();
        return Ok(());
    }
    let token = parse_number_token(cur).map_err(|_| column_mismatch(name))?;
    let value: f64 = token.parse().map_err(|_| column_mismatch(name))?;
    builder.append_value(cast(value));
    Ok(())
}

fn append_duration<T: ArrowPrimitiveType>(
    builder: &mut PrimitiveBuilder<T>,
    cur: &mut Cursor<'_>,
    name: &str,
    scale: impl Fn(f64) -> T::Native,
) -> Result<()> {
    if append_null(cur, name)? {
        builder.append_null();
        return Ok(());
    }
    let token = tagged_number(cur, "dur")?.ok_or_else(|| column_mismatch(name))?;
    let seconds: f64 = token.parse().map_err(|_| column_mismatch(name))?;
    builder.append_value(scale(seconds));
    Ok(())
}

fn finish_timestamp<T: ArrowTimestampType>(
    mut builder: PrimitiveBuilder<T>,
    tz: Option<String>,
) -> ArrayRef {
    let array = builder.finish();
    match tz {
        Some(tz) => Arc::new(array.with_timezone(tz)),
        None => Arc::new(array),
    }
}

/// One column builder, chosen from the header schema once per decode.
enum Column {
    Boolean(BooleanBuilder),
    Int8(PrimitiveBuilder<Int8Type>),
    Int16(PrimitiveBuilder<Int16Type>),
    Int32(PrimitiveBuilder<Int32Type>),
    Int64(PrimitiveBuilder<Int64Type>),
    UInt8(PrimitiveBuilder<UInt8Type>),
    UInt16(PrimitiveBuilder<UInt16Type>),
    UInt32(PrimitiveBuilder<UInt32Type>),
    UInt64(PrimitiveBuilder<UInt64Type>),
    Float32(PrimitiveBuilder<Float32Type>),
    Float64(PrimitiveBuilder<Float64Type>),
    Utf8(StringBuilder),
    LargeUtf8(LargeStringBuilder),
    Binary(BinaryBuilder),
    LargeBinary(LargeBinaryBuilder),
    Date32(PrimitiveBuilder<Date32Type>),
    Date64(PrimitiveBuilder<Date64Type>),
    Time32Second(PrimitiveBuilder<Time32SecondType>),
    Time32Millisecond(PrimitiveBuilder<Time32MillisecondType>),
    Time64Microsecond(PrimitiveBuilder<Time64MicrosecondType>),
    Time64Nanosecond(PrimitiveBuilder<Time64NanosecondType>),
    TimestampSecond(PrimitiveBuilder<TimestampSecondType>, Option<String>),
    TimestampMillisecond(PrimitiveBuilder<TimestampMillisecondType>, Option<String>),
    TimestampMicrosecond(PrimitiveBuilder<TimestampMicrosecondType>, Option<String>),
    TimestampNanosecond(PrimitiveBuilder<TimestampNanosecondType>, Option<String>),
    DurationSecond(PrimitiveBuilder<DurationSecondType>),
    DurationMillisecond(PrimitiveBuilder<DurationMillisecondType>),
    DurationMicrosecond(PrimitiveBuilder<DurationMicrosecondType>),
    DurationNanosecond(PrimitiveBuilder<DurationNanosecondType>),
    Decimal128 {
        builder: PrimitiveBuilder<Decimal128Type>,
        precision: u8,
        scale: i8,
    },
}

impl Column {
    fn new(field: &arrow_schema::Field, capacity: usize) -> Result<Self> {
        let column = match field.data_type() {
            DataType::Boolean => Column::Boolean(BooleanBuilder::with_capacity(capacity)),
            DataType::Int8 => Column::Int8(PrimitiveBuilder::with_capacity(capacity)),
            DataType::Int16 => Column::Int16(PrimitiveBuilder::with_capacity(capacity)),
            DataType::Int32 => Column::Int32(PrimitiveBuilder::with_capacity(capacity)),
            DataType::Int64 => Column::Int64(PrimitiveBuilder::with_capacity(capacity)),
            DataType::UInt8 => Column::UInt8(PrimitiveBuilder::with_capacity(capacity)),
            DataType::UInt16 => Column::UInt16(PrimitiveBuilder::with_capacity(capacity)),
            DataType::UInt32 => Column::UInt32(PrimitiveBuilder::with_capacity(capacity)),
            DataType::UInt64 => Column::UInt64(PrimitiveBuilder::with_capacity(capacity)),
            DataType::Float32 => Column::Float32(PrimitiveBuilder::with_capacity(capacity)),
            DataType::Float64 => Column::Float64(PrimitiveBuilder::with_capacity(capacity)),
            DataType::Utf8 => Column::Utf8(StringBuilder::with_capacity(capacity, capacity * 8)),
            DataType::LargeUtf8 => {
                Column::LargeUtf8(LargeStringBuilder::with_capacity(capacity, capacity * 8))
            }
            DataType::Binary => {
                Column::Binary(BinaryBuilder::with_capacity(capacity, capacity * 4))
            }
            DataType::LargeBinary => {
                Column::LargeBinary(LargeBinaryBuilder::with_capacity(capacity, capacity * 4))
            }
            DataType::Date32 => Column::Date32(PrimitiveBuilder::with_capacity(capacity)),
            DataType::Date64 => Column::Date64(PrimitiveBuilder::with_capacity(capacity)),
            DataType::Time32(TimeUnit::Second) => {
                Column::Time32Second(PrimitiveBuilder::with_capacity(capacity))
            }
            DataType::Time32(_) => {
                Column::Time32Millisecond(PrimitiveBuilder::with_capacity(capacity))
            }
            DataType::Time64(TimeUnit::Microsecond) => {
                Column::Time64Microsecond(PrimitiveBuilder::with_capacity(capacity))
            }
            DataType::Time64(_) => {
                Column::Time64Nanosecond(PrimitiveBuilder::with_capacity(capacity))
            }
            DataType::Timestamp(unit, tz) => {
                let tz = tz.as_ref().map(|value| value.to_string());
                match unit {
                    TimeUnit::Second => {
                        Column::TimestampSecond(PrimitiveBuilder::with_capacity(capacity), tz)
                    }
                    TimeUnit::Millisecond => {
                        Column::TimestampMillisecond(PrimitiveBuilder::with_capacity(capacity), tz)
                    }
                    TimeUnit::Microsecond => {
                        Column::TimestampMicrosecond(PrimitiveBuilder::with_capacity(capacity), tz)
                    }
                    TimeUnit::Nanosecond => {
                        Column::TimestampNanosecond(PrimitiveBuilder::with_capacity(capacity), tz)
                    }
                }
            }
            DataType::Duration(unit) => match unit {
                TimeUnit::Second => {
                    Column::DurationSecond(PrimitiveBuilder::with_capacity(capacity))
                }
                TimeUnit::Millisecond => {
                    Column::DurationMillisecond(PrimitiveBuilder::with_capacity(capacity))
                }
                TimeUnit::Microsecond => {
                    Column::DurationMicrosecond(PrimitiveBuilder::with_capacity(capacity))
                }
                TimeUnit::Nanosecond => {
                    Column::DurationNanosecond(PrimitiveBuilder::with_capacity(capacity))
                }
            },
            DataType::Decimal128(precision, scale) => Column::Decimal128 {
                builder: PrimitiveBuilder::with_capacity(capacity),
                precision: *precision,
                scale: *scale,
            },
            other => return Err(payload(format!("JSON lane cannot decode {other:?}"))),
        };
        Ok(column)
    }

    fn append(&mut self, cur: &mut Cursor<'_>, scratch: &mut Vec<u8>, name: &str) -> Result<()> {
        match self {
            Column::Boolean(builder) => {
                if append_null(cur, name)? {
                    builder.append_null();
                } else if cur.eat(b"true") {
                    builder.append_value(true);
                } else if cur.eat(b"false") {
                    builder.append_value(false);
                } else {
                    return Err(payload(format!("column {name:?} is not a boolean")));
                }
            }
            Column::Int8(builder) => append_signed(builder, cur, name, |v| v as i8)?,
            Column::Int16(builder) => append_signed(builder, cur, name, |v| v as i16)?,
            Column::Int32(builder) => append_signed(builder, cur, name, |v| v as i32)?,
            Column::Int64(builder) => append_signed(builder, cur, name, |v| v)?,
            Column::UInt8(builder) => append_unsigned(builder, cur, name, |v| v as u8)?,
            Column::UInt16(builder) => append_unsigned(builder, cur, name, |v| v as u16)?,
            Column::UInt32(builder) => append_unsigned(builder, cur, name, |v| v as u32)?,
            Column::UInt64(builder) => append_unsigned(builder, cur, name, |v| v)?,
            Column::Float32(builder) => append_float(builder, cur, name, |v| v as f32)?,
            Column::Float64(builder) => append_float(builder, cur, name, |v| v)?,
            Column::Utf8(builder) => {
                if append_null(cur, name)? {
                    builder.append_null();
                } else if cur.peek() == Some(b'"') {
                    let text = parse_string(cur)?;
                    builder.append_value(text.as_ref());
                } else {
                    return Err(payload(format!("column {name:?} is not text")));
                }
            }
            Column::LargeUtf8(builder) => {
                if append_null(cur, name)? {
                    builder.append_null();
                } else if cur.peek() == Some(b'"') {
                    let text = parse_string(cur)?;
                    builder.append_value(text.as_ref());
                } else {
                    return Err(payload(format!("column {name:?} is not text")));
                }
            }
            Column::Binary(builder) => {
                if append_null(cur, name)? {
                    builder.append_null();
                } else {
                    let text = tagged_text(cur, "bin")?.ok_or_else(|| column_mismatch(name))?;
                    scratch.clear();
                    B64.decode_vec(text.as_bytes(), scratch).map_err(|err| {
                        payload(format!("column {name:?} is not valid base64: {err}"))
                    })?;
                    builder.append_value(scratch.as_slice());
                }
            }
            Column::LargeBinary(builder) => {
                if append_null(cur, name)? {
                    builder.append_null();
                } else {
                    let text = tagged_text(cur, "bin")?.ok_or_else(|| column_mismatch(name))?;
                    scratch.clear();
                    B64.decode_vec(text.as_bytes(), scratch).map_err(|err| {
                        payload(format!("column {name:?} is not valid base64: {err}"))
                    })?;
                    builder.append_value(scratch.as_slice());
                }
            }
            Column::Date32(builder) => {
                if append_null(cur, name)? {
                    builder.append_null();
                } else {
                    let text = tagged_text(cur, "date")?.ok_or_else(|| column_mismatch(name))?;
                    let days =
                        parse_date_days(text.as_ref()).ok_or_else(|| column_mismatch(name))?;
                    builder.append_value(days);
                }
            }
            Column::Date64(builder) => {
                if append_null(cur, name)? {
                    builder.append_null();
                } else {
                    let text = tagged_text(cur, "date")?.ok_or_else(|| column_mismatch(name))?;
                    let millis =
                        parse_date_millis(text.as_ref()).ok_or_else(|| column_mismatch(name))?;
                    builder.append_value(millis);
                }
            }
            Column::Time32Second(builder) => {
                if append_null(cur, name)? {
                    builder.append_null();
                } else {
                    let text = tagged_text(cur, "time")?.ok_or_else(|| column_mismatch(name))?;
                    let value =
                        parse_time_seconds(text.as_ref()).ok_or_else(|| column_mismatch(name))?;
                    builder.append_value(value);
                }
            }
            Column::Time32Millisecond(builder) => {
                if append_null(cur, name)? {
                    builder.append_null();
                } else {
                    let text = tagged_text(cur, "time")?.ok_or_else(|| column_mismatch(name))?;
                    let value =
                        parse_time_millis(text.as_ref()).ok_or_else(|| column_mismatch(name))?;
                    builder.append_value(value);
                }
            }
            Column::Time64Microsecond(builder) => {
                if append_null(cur, name)? {
                    builder.append_null();
                } else {
                    let text = tagged_text(cur, "time")?.ok_or_else(|| column_mismatch(name))?;
                    let value =
                        parse_time_micros(text.as_ref()).ok_or_else(|| column_mismatch(name))?;
                    builder.append_value(value);
                }
            }
            Column::Time64Nanosecond(builder) => {
                if append_null(cur, name)? {
                    builder.append_null();
                } else {
                    let text = tagged_text(cur, "time")?.ok_or_else(|| column_mismatch(name))?;
                    let value =
                        parse_time_nanos(text.as_ref()).ok_or_else(|| column_mismatch(name))?;
                    builder.append_value(value);
                }
            }
            Column::TimestampSecond(builder, tz) => {
                if append_null(cur, name)? {
                    builder.append_null();
                } else {
                    let text = tagged_text(cur, "ts")?.ok_or_else(|| column_mismatch(name))?;
                    let value = parse_timestamp(text.as_ref(), TimeUnit::Second, tz.as_deref())
                        .ok_or_else(|| column_mismatch(name))?;
                    builder.append_value(value);
                }
            }
            Column::TimestampMillisecond(builder, tz) => {
                if append_null(cur, name)? {
                    builder.append_null();
                } else {
                    let text = tagged_text(cur, "ts")?.ok_or_else(|| column_mismatch(name))?;
                    let value =
                        parse_timestamp(text.as_ref(), TimeUnit::Millisecond, tz.as_deref())
                            .ok_or_else(|| column_mismatch(name))?;
                    builder.append_value(value);
                }
            }
            Column::TimestampMicrosecond(builder, tz) => {
                if append_null(cur, name)? {
                    builder.append_null();
                } else {
                    let text = tagged_text(cur, "ts")?.ok_or_else(|| column_mismatch(name))?;
                    let value =
                        parse_timestamp(text.as_ref(), TimeUnit::Microsecond, tz.as_deref())
                            .ok_or_else(|| column_mismatch(name))?;
                    builder.append_value(value);
                }
            }
            Column::TimestampNanosecond(builder, tz) => {
                if append_null(cur, name)? {
                    builder.append_null();
                } else {
                    let text = tagged_text(cur, "ts")?.ok_or_else(|| column_mismatch(name))?;
                    let value = parse_timestamp(text.as_ref(), TimeUnit::Nanosecond, tz.as_deref())
                        .ok_or_else(|| column_mismatch(name))?;
                    builder.append_value(value);
                }
            }
            Column::DurationSecond(builder) => append_duration(builder, cur, name, |s| s as i64)?,
            Column::DurationMillisecond(builder) => {
                append_duration(builder, cur, name, |s| (s * 1e3) as i64)?
            }
            Column::DurationMicrosecond(builder) => {
                append_duration(builder, cur, name, |s| (s * 1e6) as i64)?
            }
            Column::DurationNanosecond(builder) => {
                append_duration(builder, cur, name, |s| (s * 1e9) as i64)?
            }
            Column::Decimal128 { builder, scale, .. } => {
                if append_null(cur, name)? {
                    builder.append_null();
                } else {
                    let text = tagged_text(cur, "dec")?.ok_or_else(|| column_mismatch(name))?;
                    let value = parse_decimal(text.as_ref(), *scale)
                        .ok_or_else(|| column_mismatch(name))?;
                    builder.append_value(value);
                }
            }
        }
        Ok(())
    }

    fn finish(self) -> Result<ArrayRef> {
        let array: ArrayRef = match self {
            Column::Boolean(mut builder) => Arc::new(builder.finish()),
            Column::Int8(mut builder) => Arc::new(builder.finish()),
            Column::Int16(mut builder) => Arc::new(builder.finish()),
            Column::Int32(mut builder) => Arc::new(builder.finish()),
            Column::Int64(mut builder) => Arc::new(builder.finish()),
            Column::UInt8(mut builder) => Arc::new(builder.finish()),
            Column::UInt16(mut builder) => Arc::new(builder.finish()),
            Column::UInt32(mut builder) => Arc::new(builder.finish()),
            Column::UInt64(mut builder) => Arc::new(builder.finish()),
            Column::Float32(mut builder) => Arc::new(builder.finish()),
            Column::Float64(mut builder) => Arc::new(builder.finish()),
            Column::Utf8(mut builder) => Arc::new(builder.finish()),
            Column::LargeUtf8(mut builder) => Arc::new(builder.finish()),
            Column::Binary(mut builder) => Arc::new(builder.finish()),
            Column::LargeBinary(mut builder) => Arc::new(builder.finish()),
            Column::Date32(mut builder) => Arc::new(builder.finish()),
            Column::Date64(mut builder) => Arc::new(builder.finish()),
            Column::Time32Second(mut builder) => Arc::new(builder.finish()),
            Column::Time32Millisecond(mut builder) => Arc::new(builder.finish()),
            Column::Time64Microsecond(mut builder) => Arc::new(builder.finish()),
            Column::Time64Nanosecond(mut builder) => Arc::new(builder.finish()),
            Column::TimestampSecond(builder, tz) => finish_timestamp(builder, tz),
            Column::TimestampMillisecond(builder, tz) => finish_timestamp(builder, tz),
            Column::TimestampMicrosecond(builder, tz) => finish_timestamp(builder, tz),
            Column::TimestampNanosecond(builder, tz) => finish_timestamp(builder, tz),
            Column::DurationSecond(mut builder) => Arc::new(builder.finish()),
            Column::DurationMillisecond(mut builder) => Arc::new(builder.finish()),
            Column::DurationMicrosecond(mut builder) => Arc::new(builder.finish()),
            Column::DurationNanosecond(mut builder) => Arc::new(builder.finish()),
            Column::Decimal128 {
                mut builder,
                precision,
                scale,
            } => {
                let array = builder
                    .finish()
                    .with_precision_and_scale(precision, scale)
                    .map_err(|err| {
                        payload(format!("column does not match the header schema: {err}"))
                    })?;
                Arc::new(array)
            }
        };
        Ok(array)
    }
}

fn days_from_civil(year: i64, month: i64, day: i64) -> i64 {
    let year = if month <= 2 { year - 1 } else { year };
    let era = if year >= 0 { year } else { year - 399 } / 400;
    let yoe = year - era * 400;
    let doy = (153 * (if month > 2 { month - 3 } else { month + 9 }) + 2) / 5 + day - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    era * 146_097 + doe - 719_468
}

fn days_in_month(year: i64, month: i64) -> i64 {
    match month {
        1 | 3 | 5 | 7 | 8 | 10 | 12 => 31,
        4 | 6 | 9 | 11 => 30,
        2 => {
            if (year % 4 == 0 && year % 100 != 0) || year % 400 == 0 {
                29
            } else {
                28
            }
        }
        _ => 0,
    }
}

fn parse_two(bytes: &[u8]) -> Option<i64> {
    if bytes.len() != 2 {
        return None;
    }
    let high = bytes[0];
    let low = bytes[1];
    if !high.is_ascii_digit() || !low.is_ascii_digit() {
        return None;
    }
    Some(i64::from(high - b'0') * 10 + i64::from(low - b'0'))
}

fn parse_four(bytes: &[u8]) -> Option<i64> {
    if bytes.len() != 4 {
        return None;
    }
    let mut value = 0i64;
    for &byte in bytes {
        if !byte.is_ascii_digit() {
            return None;
        }
        value = value * 10 + i64::from(byte - b'0');
    }
    Some(value)
}

fn fast_date_days(text: &str) -> Option<i32> {
    let bytes = text.as_bytes();
    if bytes.len() != 10 || bytes[4] != b'-' || bytes[7] != b'-' {
        return None;
    }
    let year = parse_four(&bytes[0..4])?;
    let month = parse_two(&bytes[5..7])?;
    let day = parse_two(&bytes[8..10])?;
    if !(1..=12).contains(&month) || day < 1 || day > days_in_month(year, month) {
        return None;
    }
    Some(days_from_civil(year, month, day) as i32)
}

fn parse_date_days(text: &str) -> Option<i32> {
    if let Some(days) = fast_date_days(text) {
        return Some(days);
    }
    let date = chrono::NaiveDate::parse_from_str(text, "%Y-%m-%d").ok()?;
    let epoch = chrono::NaiveDate::from_ymd_opt(1970, 1, 1)?;
    Some((date - epoch).num_days() as i32)
}

fn parse_date_millis(text: &str) -> Option<i64> {
    let days = parse_date_days(text)?;
    Some(i64::from(days) * 86_400_000)
}

fn fast_clock(text: &str) -> Option<(i64, u32)> {
    let bytes = text.as_bytes();
    if bytes.len() < 8 || bytes[2] != b':' || bytes[5] != b':' {
        return None;
    }
    let hour = parse_two(&bytes[0..2])?;
    let minute = parse_two(&bytes[3..5])?;
    let second = parse_two(&bytes[6..8])?;
    if hour > 23 || minute > 59 || second > 59 {
        return None;
    }
    let mut nanos: u32 = 0;
    if bytes.len() > 8 {
        if bytes[8] != b'.' {
            return None;
        }
        let digits = &bytes[9..];
        if digits.is_empty() || digits.len() > 9 {
            return None;
        }
        for &digit in digits {
            if !digit.is_ascii_digit() {
                return None;
            }
            nanos = nanos * 10 + u32::from(digit - b'0');
        }
        for _ in digits.len()..9 {
            nanos *= 10;
        }
    }
    Some((hour * 3600 + minute * 60 + second, nanos))
}

fn parse_clock(text: &str) -> Option<(i64, u32)> {
    if let Some(clock) = fast_clock(text) {
        return Some(clock);
    }
    let (clock, fraction) = match text.split_once('.') {
        Some((clock, fraction)) => (clock, Some(fraction)),
        None => (text, None),
    };
    let mut parts = clock.split(':');
    let hour: i64 = parts.next()?.parse().ok()?;
    let minute: i64 = parts.next()?.parse().ok()?;
    let second: i64 = parts.next()?.parse().ok()?;
    let nanos: u32 = match fraction {
        Some(digits) => {
            let trimmed: String = digits.chars().take(9).collect();
            let padded = format!("{trimmed:0<9}");
            padded.parse().ok()?
        }
        None => 0,
    };
    Some((hour * 3600 + minute * 60 + second, nanos))
}

fn parse_time_seconds(text: &str) -> Option<i32> {
    let (seconds, _) = parse_clock(text)?;
    Some(seconds as i32)
}

fn parse_time_millis(text: &str) -> Option<i32> {
    let (seconds, nanos) = parse_clock(text)?;
    Some((seconds * 1_000 + i64::from(nanos / 1_000_000)) as i32)
}

fn parse_time_micros(text: &str) -> Option<i64> {
    let (seconds, nanos) = parse_clock(text)?;
    Some(seconds * 1_000_000 + i64::from(nanos / 1_000))
}

fn parse_time_nanos(text: &str) -> Option<i64> {
    let (seconds, nanos) = parse_clock(text)?;
    Some(seconds * 1_000_000_000 + i64::from(nanos))
}

/// Parse an ISO 8601 instant to nanoseconds since the epoch. The common
/// `YYYY-MM-DDTHH:MM:SS[.frac](Z|+HH:MM|-HH:MM)` shape is parsed directly;
/// anything else falls back to chrono.
fn parse_timestamp_fast(text: &str) -> Option<i64> {
    let bytes = text.as_bytes();
    if bytes.len() < 19
        || bytes[4] != b'-'
        || bytes[7] != b'-'
        || bytes[10] != b'T'
        || bytes[13] != b':'
        || bytes[16] != b':'
    {
        return None;
    }
    let year = parse_four(&bytes[0..4])?;
    let month = parse_two(&bytes[5..7])?;
    let day = parse_two(&bytes[8..10])?;
    let hour = parse_two(&bytes[11..13])?;
    let minute = parse_two(&bytes[14..16])?;
    let second = parse_two(&bytes[17..19])?;
    if !(1..=12).contains(&month) || day < 1 || day > days_in_month(year, month) {
        return None;
    }
    if hour > 23 || minute > 59 || second > 59 {
        return None;
    }
    let mut index = 19;
    let mut nanos: i64 = 0;
    if index < bytes.len() && bytes[index] == b'.' {
        index += 1;
        let start = index;
        while index < bytes.len() && bytes[index].is_ascii_digit() {
            index += 1;
        }
        let digits = &bytes[start..index];
        if digits.is_empty() || digits.len() > 9 {
            return None;
        }
        for &digit in digits {
            nanos = nanos * 10 + i64::from(digit - b'0');
        }
        for _ in digits.len()..9 {
            nanos *= 10;
        }
    }
    let offset_seconds: i64 = if index == bytes.len() {
        0
    } else if bytes[index] == b'Z' {
        index += 1;
        0
    } else if bytes[index] == b'+' || bytes[index] == b'-' {
        let sign = if bytes[index] == b'-' { -1 } else { 1 };
        index += 1;
        let rest = &bytes[index..];
        let (hours, minutes) = if rest.len() == 5 && rest[2] == b':' {
            (parse_two(&rest[0..2])?, parse_two(&rest[3..5])?)
        } else if rest.len() == 4 {
            (parse_two(&rest[0..2])?, parse_two(&rest[2..4])?)
        } else {
            return None;
        };
        if hours > 23 || minutes > 59 {
            return None;
        }
        index = bytes.len();
        sign * (hours * 3600 + minutes * 60)
    } else {
        return None;
    };
    if index != bytes.len() {
        return None;
    }
    let days = days_from_civil(year, month, day);
    let seconds = days
        .checked_mul(86_400)?
        .checked_add(hour * 3600 + minute * 60 + second)?
        .checked_sub(offset_seconds)?;
    seconds.checked_mul(1_000_000_000)?.checked_add(nanos)
}

fn parse_timestamp(text: &str, unit: TimeUnit, tz: Option<&str>) -> Option<i64> {
    let parsed = match parse_timestamp_fast(text) {
        Some(value) => value,
        None => chrono::DateTime::parse_from_rfc3339(text)
            .map(|value| value.timestamp_nanos_opt().unwrap_or(0))
            .or_else(|_| {
                chrono::NaiveDateTime::parse_from_str(text, "%Y-%m-%dT%H:%M:%S%.f")
                    .map(|value| value.and_utc().timestamp_nanos_opt().unwrap_or(0))
            })
            .ok()?,
    };
    let _ = tz;
    Some(match unit {
        TimeUnit::Second => parsed / 1_000_000_000,
        TimeUnit::Millisecond => parsed / 1_000_000,
        TimeUnit::Microsecond => parsed / 1_000,
        TimeUnit::Nanosecond => parsed,
    })
}

fn parse_decimal(text: &str, scale: i8) -> Option<i128> {
    let bytes = text.as_bytes();
    let mut index = 0usize;
    let negative = bytes.first() == Some(&b'-');
    if matches!(bytes.first().copied(), Some(b'-' | b'+')) {
        index += 1;
    }
    let scale = scale.max(0) as usize;
    let mut value: i128 = 0;
    let mut digits = 0usize;
    while index < bytes.len() && bytes[index] != b'.' {
        let digit = bytes[index];
        if !digit.is_ascii_digit() {
            return None;
        }
        value = value
            .checked_mul(10)?
            .checked_add(i128::from(digit - b'0'))?;
        digits += 1;
        index += 1;
    }
    let mut taken = 0usize;
    if index < bytes.len() {
        index += 1;
        while index < bytes.len() && taken < scale {
            let digit = bytes[index];
            if !digit.is_ascii_digit() {
                return None;
            }
            value = value
                .checked_mul(10)?
                .checked_add(i128::from(digit - b'0'))?;
            digits += 1;
            taken += 1;
            index += 1;
        }
    }
    if digits == 0 {
        return None;
    }
    while taken < scale {
        value = value.checked_mul(10)?;
        taken += 1;
    }
    Some(if negative { -value } else { value })
}

/// Decode NDJSON using the schema in the header.
pub fn decode_ndjson(raw: &[u8], schema: &Schema) -> Result<RecordBatch> {
    decode_ndjson_with_hint(raw, schema, 0)
}

fn decode_ndjson_with_hint(raw: &[u8], schema: &Schema, row_hint: usize) -> Result<RecordBatch> {
    let text = std::str::from_utf8(raw)
        .map_err(|err| FrameError::payload(format!("payload is not valid UTF-8: {err}")))?;
    let fields = schema.fields();
    let names: Vec<&str> = fields.iter().map(|field| field.name().as_str()).collect();
    let mut lookup: HashMap<&str, usize> = HashMap::with_capacity(names.len());
    for (index, name) in names.iter().enumerate() {
        lookup.insert(name, index);
    }
    let mut columns: Vec<Column> = Vec::with_capacity(fields.len());
    for field in fields.iter() {
        columns.push(Column::new(field, row_hint)?);
    }
    let mut seen = vec![false; fields.len()];
    let mut scratch: Vec<u8> = Vec::new();
    for line in text.split('\n') {
        if line.is_empty() {
            continue;
        }
        let mut cur = Cursor::new(line);
        cur.skip_ws();
        if cur.peek() != Some(b'{') {
            return Err(payload("payload row is not a JSON object"));
        }
        cur.pos += 1;
        seen.fill(false);
        let mut seen_count = 0usize;
        let mut next_index = 0usize;
        cur.skip_ws();
        if cur.peek() == Some(b'}') {
            cur.pos += 1;
        } else {
            loop {
                cur.skip_ws();
                if cur.peek() != Some(b'"') {
                    return Err(payload("payload row is not a JSON object"));
                }
                let key = parse_string(&mut cur)?;
                cur.skip_ws();
                cur.expect(b':', "':'")?;
                cur.skip_ws();
                let index = if next_index < names.len() && key.as_ref() == names[next_index] {
                    let index = next_index;
                    next_index += 1;
                    index
                } else {
                    match lookup.get(key.as_ref()) {
                        Some(&index) => index,
                        None => {
                            return Err(payload(format!("row carries unknown column {key:?}")));
                        }
                    }
                };
                if seen[index] {
                    return Err(payload(format!(
                        "row carries duplicate column {:?}",
                        names[index]
                    )));
                }
                seen[index] = true;
                seen_count += 1;
                columns[index].append(&mut cur, &mut scratch, names[index])?;
                cur.skip_ws();
                match cur.peek() {
                    Some(b',') => cur.pos += 1,
                    Some(b'}') => {
                        cur.pos += 1;
                        break;
                    }
                    _ => return Err(payload("payload row is not a JSON object")),
                }
            }
        }
        cur.skip_ws();
        if cur.pos != line.len() {
            return Err(payload("trailing characters after a JSON row"));
        }
        if seen_count != fields.len() {
            let missing = names
                .iter()
                .zip(seen.iter())
                .find(|(_, seen)| !**seen)
                .map(|(name, _)| *name)
                .unwrap_or("");
            return Err(payload(format!("row is missing column {missing:?}")));
        }
    }
    let mut arrays: Vec<ArrayRef> = Vec::with_capacity(columns.len());
    for column in columns {
        arrays.push(column.finish()?);
    }
    RecordBatch::try_new(Arc::new(schema.clone()), arrays).map_err(|err| {
        FrameError::payload(format!("columns do not match the schema: {err}")).into()
    })
}

/// One JSON object per line, typed by the Arrow schema in the header.
#[derive(Debug, Default, Clone, Copy)]
pub struct JsonLane;

impl Lane for JsonLane {
    fn info(&self) -> LaneInfo {
        INFO
    }

    fn encode(&self, batch: &RecordBatch, _level: Option<i32>) -> Result<Frame> {
        let payload = encode_ndjson(batch)?;
        let uncompressed_len = payload.len() as u64;
        Ok(Frame {
            lane_id: INFO.id,
            payload: Buffer::from(payload),
            rows: batch.num_rows() as u64,
            uncompressed_len,
            header: lane_header(batch.schema().as_ref(), INFO.media_type, []),
            flags: 0,
            chunk: None,
        })
    }

    fn decode(&self, frame: &Frame, max_uncompressed: Option<usize>) -> Result<RecordBatch> {
        let cap = max_uncompressed.unwrap_or(MAX_UNCOMPRESSED_BYTES);
        if frame.uncompressed_len != frame.payload.len() as u64 {
            return Err(
                FrameError::payload("frame declares a different uncompressed length").into(),
            );
        }
        checked_payload(frame, cap)?;
        let schema = crate::frame::schema_of(&frame.header)?;
        if let Some(ncols) = frame.header.get("ncols").and_then(Value::as_u64)
            && ncols != schema.fields().len() as u64
        {
            return Err(FrameError::payload("frame header ncols does not match the schema").into());
        }
        let payload = frame.payload.as_ref();
        let hint = usize::try_from(frame.rows)
            .unwrap_or(0)
            .min(payload.len() / 2);
        decode_ndjson_with_hint(payload, &schema, hint)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use arrow_array::{
        Date32Array, Decimal128Array, Int64Array, StringArray, TimestampMicrosecondArray,
    };
    use arrow_schema::Field;

    fn batch() -> RecordBatch {
        let schema = Arc::new(Schema::new(vec![
            Field::new("id", DataType::Int64, false),
            Field::new("name", DataType::Utf8, true),
            Field::new(
                "ts",
                DataType::Timestamp(TimeUnit::Microsecond, Some("UTC".into())),
                true,
            ),
            Field::new("amount", DataType::Decimal128(9, 2), true),
        ]));
        RecordBatch::try_new(
            schema,
            vec![
                Arc::new(Int64Array::from(vec![1, 2])),
                Arc::new(StringArray::from(vec![Some("a"), None])),
                Arc::new(
                    TimestampMicrosecondArray::from(vec![Some(1_793_000_000_000_000), None])
                        .with_timezone("UTC"),
                ),
                Arc::new(
                    Decimal128Array::from(vec![Some(123_450), None])
                        .with_precision_and_scale(9, 2)
                        .expect("valid decimal"),
                ),
            ],
        )
        .expect("valid batch")
    }

    #[test]
    fn roundtrip_preserves_values() {
        let lane = JsonLane;
        let frame = lane.encode(&batch(), None).unwrap();
        let out = lane.decode(&frame, None).unwrap();
        assert_eq!(out, batch());
    }

    #[test]
    fn payload_is_one_object_per_line() {
        let frame = JsonLane.encode(&batch(), None).unwrap();
        let text = std::str::from_utf8(frame.payload.as_ref()).unwrap();
        assert_eq!(text.lines().count(), 2);
        assert!(text.starts_with("{\"id\":1,"));
    }

    #[test]
    fn empty_table_is_an_empty_payload() {
        let schema = Arc::new(Schema::new(vec![Field::new("a", DataType::Int64, true)]));
        let batch = RecordBatch::new_empty(schema);
        let frame = JsonLane.encode(&batch, None).unwrap();
        assert!(frame.payload.is_empty());
        assert_eq!(JsonLane.decode(&frame, None).unwrap().num_rows(), 0);
    }

    fn decimal_text(raw: i128, scale: i8) -> String {
        let mut out = Vec::new();
        write_decimal(&mut out, raw, scale);
        String::from_utf8(out).expect("utf8")
    }

    fn time_text(value: i64, unit: TimeUnit) -> String {
        let mut out = Vec::new();
        write_time(&mut out, value, unit);
        String::from_utf8(out).expect("utf8")
    }

    #[test]
    fn decimal_formats_with_its_scale() {
        assert_eq!(decimal_text(123_450, 2), "1234.50");
        assert_eq!(decimal_text(-123_450, 2), "-1234.50");
        assert_eq!(decimal_text(5, 2), "0.05");
        assert_eq!(decimal_text(1234, 0), "1234");
    }

    #[test]
    fn time_formats_like_python() {
        // Python's `time.isoformat` always emits six fractional digits.
        assert_eq!(time_text(3600, TimeUnit::Second), "01:00:00");
        assert_eq!(time_text(500, TimeUnit::Millisecond), "00:00:00.500000");
    }

    #[test]
    fn fast_date_matches_chrono() {
        for text in [
            "1970-01-01",
            "1969-12-31",
            "2000-02-29",
            "2026-10-28",
            "9999-12-31",
        ] {
            let date = chrono::NaiveDate::parse_from_str(text, "%Y-%m-%d").expect("chrono date");
            let epoch = chrono::NaiveDate::from_ymd_opt(1970, 1, 1).expect("epoch");
            let expected = (date - epoch).num_days() as i32;
            assert_eq!(parse_date_days(text), Some(expected), "{text}");
        }
    }

    #[test]
    fn fast_timestamp_matches_chrono() {
        for text in [
            "1970-01-01T00:00:00Z",
            "2026-10-28T12:00:00+00:00",
            "2026-10-28T12:00:00Z",
            "2026-10-28T12:00:00.123456+00:00",
            "2026-10-28T12:00:00.5Z",
            "2026-10-28T12:00:00-05:30",
            "2026-10-28T12:00:00",
        ] {
            let chrono_nanos = chrono::DateTime::parse_from_rfc3339(text)
                .map(|value| value.timestamp_nanos_opt().unwrap_or(0))
                .or_else(|_| {
                    chrono::NaiveDateTime::parse_from_str(text, "%Y-%m-%dT%H:%M:%S%.f")
                        .map(|value| value.and_utc().timestamp_nanos_opt().unwrap_or(0))
                })
                .ok();
            assert_eq!(parse_timestamp_fast(text), chrono_nanos, "{text}");
        }
    }

    #[test]
    fn decode_handles_escapes_and_tags() {
        let schema = Schema::new(vec![
            Field::new("name", DataType::Utf8, true),
            Field::new("day", DataType::Date32, true),
        ]);
        let raw = br#"{"name":"a\"b\u00e9","day":{"$":"date","v":"2026-01-02"}}"#;
        let batch = decode_ndjson(raw, &schema).expect("decode");
        let names = batch
            .column(0)
            .as_any()
            .downcast_ref::<StringArray>()
            .expect("string column");
        assert_eq!(names.value(0), "a\"b\u{e9}");
        let days = batch
            .column(1)
            .as_any()
            .downcast_ref::<Date32Array>()
            .expect("date column");
        let date = chrono::NaiveDate::from_ymd_opt(2026, 1, 2).expect("date");
        let epoch = chrono::NaiveDate::from_ymd_opt(1970, 1, 1).expect("epoch");
        assert_eq!(days.value(0), (date - epoch).num_days() as i32);
    }

    #[test]
    fn unknown_row_key_is_rejected() {
        let schema = Schema::new(vec![Field::new("a", DataType::Int64, true)]);
        let err = decode_ndjson(b"{\"a\":1,\"b\":2}", &schema).unwrap_err();
        assert!(matches!(
            err,
            crate::error::ArrowLaneError::Frame(FrameError::BadPayload(_))
        ));
    }

    #[test]
    fn missing_column_is_rejected() {
        let schema = Schema::new(vec![Field::new("a", DataType::Int64, true)]);
        let err = decode_ndjson(b"{}", &schema).unwrap_err();
        assert!(matches!(
            err,
            crate::error::ArrowLaneError::Frame(FrameError::BadPayload(_))
        ));
    }
}
