#include "arrowlane/lanes.hpp"

#include "detail/lanes_internal.hpp"

#include <algorithm>
#include <charconv>
#include <cmath>
#include <cstdio>
#include <cstring>
#include <format>
#include <iterator>
#include <limits>
#include <string>
#include <vector>

#include "arrowlane/base64.hpp"
#include "arrowlane/digest.hpp"
#include "arrowlane/json.hpp"
#include "arrowlane/schema.hpp"
#include "arrowlane/version.hpp"
#include "detail/bytes.hpp"
#include "detail/decimal.hpp"

namespace arrowlane {
namespace {

constexpr std::size_t kMaxLineBytes = 1'000'000;

Error bad_row(const std::string& name, std::size_t row, const std::string& what) {
    return make_error(Code::BadHeader, "column " + name + " row " +
                                           std::to_string(row) + " " + what);
}

std::int64_t floor_div(std::int64_t left, std::int64_t right) {
    std::int64_t quotient = left / right;
    if ((left % right != 0) && ((left < 0) != (right < 0))) --quotient;
    return quotient;
}

struct Civil {
    int year = 1970;
    unsigned month = 1;
    unsigned day = 1;
};

Civil civil_from_days(std::int64_t days) {
    days += 719468;
    const std::int64_t era = (days >= 0 ? days : days - 146096) / 146097;
    const std::int64_t doe = days - era * 146097;
    const std::int64_t yoe = (doe - doe / 1460 + doe / 36524 - doe / 146096) / 365;
    const std::int64_t year = yoe + era * 400;
    const std::int64_t doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    const std::int64_t mp = (5 * doy + 2) / 153;
    const std::int64_t day = doy - (153 * mp + 2) / 5 + 1;
    const std::int64_t month = mp < 10 ? mp + 3 : mp - 9;
    Civil civil;
    civil.year = static_cast<int>(month <= 2 ? year + 1 : year);
    civil.month = static_cast<unsigned>(month);
    civil.day = static_cast<unsigned>(day);
    return civil;
}

std::int64_t days_from_civil(int year, unsigned month, unsigned day) {
    year -= month <= 2 ? 1 : 0;
    const std::int64_t era = (year >= 0 ? year : year - 399) / 400;
    const std::int64_t yoe = year - era * 400;
    const std::int64_t doy =
        (153 * (static_cast<std::int64_t>(month) + (month > 2 ? -3 : 9)) + 2) / 5 +
        static_cast<std::int64_t>(day) - 1;
    const std::int64_t doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    return era * 146097 + doe - 719468;
}

void append_date(std::string& out, std::int64_t days) {
    const Civil civil = civil_from_days(days);
    std::format_to(std::back_inserter(out), "{:04d}-{:02d}-{:02d}", civil.year, civil.month,
                   civil.day);
}

void append_time(std::string& out, std::int64_t seconds, std::int64_t micros) {
    const int hour = static_cast<int>(seconds / 3600);
    const int minute = static_cast<int>((seconds / 60) % 60);
    const int second = static_cast<int>(seconds % 60);
    const int fraction = static_cast<int>(micros);
    if (fraction == 0) {
        std::format_to(std::back_inserter(out), "{:02d}:{:02d}:{:02d}", hour, minute, second);
    } else {
        std::format_to(std::back_inserter(out), "{:02d}:{:02d}:{:02d}.{:06d}", hour, minute,
                       second, fraction);
    }
}

Result<void> split_unit(std::int64_t value, std::uint8_t unit, std::int64_t& seconds,
                        std::int64_t& micros) {
    switch (unit) {
        case 0:
            seconds = value;
            micros = 0;
            break;
        case 1:
            seconds = floor_div(value, 1'000);
            micros = (value - seconds * 1'000) * 1'000;
            break;
        case 2:
            seconds = floor_div(value, 1'000'000);
            micros = value - seconds * 1'000'000;
            break;
        case 3:
            seconds = floor_div(value, 1'000'000'000);
            micros = (value - seconds * 1'000'000'000) / 1'000;
            break;
        default:
            return std::unexpected(make_error(Code::Invalid, "unit must be 0..3"));
    }
    return {};
}

void append_timestamp(std::string& out, std::int64_t seconds, std::int64_t micros,
                      const std::string& timezone) {
    const std::int64_t days = floor_div(seconds, 86'400);
    const std::int64_t rest = seconds - days * 86'400;
    append_date(out, days);
    out.push_back('T');
    append_time(out, rest, micros);
    if (!timezone.empty()) out += "+00:00";
}

std::string_view bytes_as_text(std::span<const std::byte> bytes) {
    if (bytes.empty()) return {};
    return std::string_view(reinterpret_cast<const char*>(bytes.data()), bytes.size());
}

// Numbers are written exactly as write_number writes them in src/json.cpp, so
// the payload bytes do not move.
void append_int(std::string& out, std::int64_t value) {
    char buffer[32];
    const auto result = std::to_chars(buffer, buffer + sizeof(buffer), value);
    out.append(buffer, result.ptr);
}

void append_uint(std::string& out, std::uint64_t value) {
    char buffer[32];
    const auto result = std::to_chars(buffer, buffer + sizeof(buffer), value);
    out.append(buffer, result.ptr);
}

void append_double(std::string& out, double number) {
    if (std::isnan(number)) {
        out += "NaN";
        return;
    }
    if (std::isinf(number)) {
        out += number < 0 ? "-Infinity" : "Infinity";
        return;
    }
    char buffer[64];
    const auto result = std::to_chars(buffer, buffer + sizeof(buffer), number,
                                      std::chars_format::general);
    bool marker = false;
    for (const char* cursor = buffer; cursor != result.ptr; ++cursor) {
        if (*cursor == '.' || *cursor == 'e' || *cursor == 'E') {
            marker = true;
            break;
        }
    }
    out.append(buffer, result.ptr);
    if (!marker) out += ".0";
}

// The tag object prefix: {"$":"tag","v":
void append_tag(std::string& out, const char* tag) {
    out += "{\"$\":\"";
    out += tag;
    out += "\",\"v\":";
}

// Writes one value straight into the payload. No JsonValue and no std::string
// per value: the payload is the only buffer.
Result<void> append_value(std::string& out, const Field& field, const Column& column,
                          std::int64_t row, const Column* values = nullptr) {
    const Type& type = field.type;
    const std::size_t index = static_cast<std::size_t>(row);
    const std::size_t width = type.width();

    // A dictionary field carries int32 indices. Recursing with values == nullptr
    // disables this branch, so the recursion terminates on the values column.
    if (field.dictionary && values != nullptr) {
        if (row < 0 ||
            index * field.dictionary->index_width + field.dictionary->index_width >
                column.data.bytes().size()) {
            return std::unexpected(
                make_error(Code::Invalid, "dictionary index is missing"));
        }
        const auto raw_index = detail::load_le<std::int32_t>(
            column.data.bytes().data() + index * field.dictionary->index_width);
        if (raw_index < 0 || static_cast<std::int64_t>(raw_index) >= values->length) {
            return std::unexpected(
                make_error(Code::Invalid, "dictionary index is out of range"));
        }
        return append_value(out, field, *values, raw_index, nullptr);
    }
    switch (type.kind) {
        case Type::Kind::Null:
            out += "null";
            return {};
        case Type::Kind::Bool: {
            const std::byte byte = column.data[index / 8];
            const bool set = (byte & (std::byte{1} << (index % 8))) != std::byte{0};
            out += set ? "true" : "false";
            return {};
        }
        case Type::Kind::Int: {
            const auto raw = column.data.bytes().subspan(index * width, width);
            if (!type.is_signed) {
                std::uint64_t value = 0;
                switch (width) {
                    case 1: value = detail::load_le<std::uint8_t>(raw.data()); break;
                    case 2: value = detail::load_le<std::uint16_t>(raw.data()); break;
                    case 4: value = detail::load_le<std::uint32_t>(raw.data()); break;
                    default: value = detail::load_le<std::uint64_t>(raw.data()); break;
                }
                append_uint(out, value);
                return {};
            }
            std::int64_t value = 0;
            switch (width) {
                case 1: value = detail::load_le<std::int8_t>(raw.data()); break;
                case 2: value = detail::load_le<std::int16_t>(raw.data()); break;
                case 4: value = detail::load_le<std::int32_t>(raw.data()); break;
                default: value = detail::load_le<std::int64_t>(raw.data()); break;
            }
            append_int(out, value);
            return {};
        }
        case Type::Kind::Float: {
            double value = 0.0;
            if (type.float_bits == 32) {
                value = detail::load_le<float>(column.data.bytes().data() + index * 4);
            } else {
                value = detail::load_le<double>(column.data.bytes().data() + index * 8);
            }
            if (!std::isfinite(value)) {
                out += "null";
                return {};
            }
            append_double(out, value);
            return {};
        }
        case Type::Kind::Utf8:
        case Type::Kind::LargeUtf8: {
            json_append_string(out, bytes_as_text(column.bytes_at(row)));
            return {};
        }
        case Type::Kind::Binary:
        case Type::Kind::LargeBinary: {
            append_tag(out, "bin");
            out.push_back('"');
            base64_append(out, column.bytes_at(row));
            out += "\"}";
            return {};
        }
        case Type::Kind::FixedSizeBinary: {
            append_tag(out, "bin");
            out.push_back('"');
            base64_append(out, column.data.bytes().subspan(index * width, width));
            out += "\"}";
            return {};
        }
        case Type::Kind::Decimal: {
            const auto bytes = column.data.bytes().subspan(index * width, width);
            const std::span<const std::byte, 16> fixed(bytes.data(), 16);
            append_tag(out, "dec");
            out.push_back('"');
            detail::decimal128_append(out, fixed, type.scale);
            out += "\"}";
            return {};
        }
        case Type::Kind::Date: {
            std::int64_t days = 0;
            if (type.unit == 0) {
                days = detail::load_le<std::int32_t>(column.data.bytes().data() + index * 4);
            } else {
                days = floor_div(
                    detail::load_le<std::int64_t>(column.data.bytes().data() + index * 8),
                    86'400'000);
            }
            append_tag(out, "date");
            out.push_back('"');
            append_date(out, days);
            out += "\"}";
            return {};
        }
        case Type::Kind::Time: {
            const std::int64_t raw =
                width == 4
                    ? detail::load_le<std::int32_t>(column.data.bytes().data() + index * 4)
                    : detail::load_le<std::int64_t>(column.data.bytes().data() + index * 8);
            std::int64_t seconds = 0;
            std::int64_t micros = 0;
            auto split = split_unit(raw, type.unit, seconds, micros);
            if (!split) return std::unexpected(split.error());
            append_tag(out, "time");
            out.push_back('"');
            append_time(out, seconds, micros);
            out += "\"}";
            return {};
        }
        case Type::Kind::Timestamp: {
            if (!type.timezone.empty() && type.timezone != "UTC") {
                return std::unexpected(make_error(
                    Code::Unsupported,
                    "json lane accepts only an empty or UTC timezone"));
            }
            const std::int64_t raw =
                detail::load_le<std::int64_t>(column.data.bytes().data() + index * 8);
            std::int64_t seconds = 0;
            std::int64_t micros = 0;
            auto split = split_unit(raw, type.unit, seconds, micros);
            if (!split) return std::unexpected(split.error());
            append_tag(out, "ts");
            out.push_back('"');
            append_timestamp(out, seconds, micros, type.timezone);
            out += "\"}";
            return {};
        }
        case Type::Kind::Duration: {
            const std::int64_t raw =
                detail::load_le<std::int64_t>(column.data.bytes().data() + index * 8);
            double divisor = 1.0;
            switch (type.unit) {
                case 0: divisor = 1.0; break;
                case 1: divisor = 1'000.0; break;
                case 2: divisor = 1'000'000.0; break;
                default: divisor = 1'000'000'000.0; break;
            }
            append_tag(out, "dur");
            append_double(out, static_cast<double>(raw) / divisor);
            out.push_back('}');
            return {};
        }
    }
    return std::unexpected(make_error(Code::Unsupported, "unknown type"));
}

Result<std::string> encode_json_payload(const RecordBatch& batch) {
    for (const Field& field : batch.schema.fields) {
        if (!field.type.json_supported()) {
            return std::unexpected(make_error(
                Code::Unsupported, "json lane cannot encode " + field.type.name()));
        }
    }
    std::string payload;
    payload.reserve(static_cast<std::size_t>(batch.rows()) * 64);
    for (std::int64_t row = 0; row < batch.rows(); ++row) {
        // Append straight into the payload, the only buffer.
        payload.push_back('{');
        for (std::size_t column_index = 0; column_index < batch.schema.fields.size();
             ++column_index) {
            const Field& field = batch.schema.fields[column_index];
            const Column& column = batch.columns[column_index];
            if (column_index != 0) payload.push_back(',');
            json_append_string(payload, field.name);
            payload.push_back(':');
            if (!column.valid(row)) {
                payload.append("null");
                continue;
            }
            const Column* dictionary_values = nullptr;
            if (field.dictionary) {
                for (const DictionaryColumn& dictionary : batch.dictionaries) {
                    if (dictionary.id == field.dictionary->id) {
                        dictionary_values = &dictionary.values;
                    }
                }
                if (dictionary_values == nullptr) {
                    return std::unexpected(make_error(
                        Code::Invalid, "column " + field.name + " has no dictionary"));
                }
            }
            auto appended =
                append_value(payload, field, column, row, dictionary_values);
            if (!appended) return std::unexpected(appended.error());
        }
        payload.push_back('}');
        if (row + 1 < batch.rows()) payload.push_back('\n');
    }
    return payload;
}

struct Cursor {
    std::string_view text;
    std::size_t pos = 0;

    [[nodiscard]] bool done() const noexcept { return pos >= text.size(); }
    [[nodiscard]] bool take(char symbol) {
        if (!done() && text[pos] == symbol) {
            ++pos;
            return true;
        }
        return false;
    }
    [[nodiscard]] Result<std::int64_t> take_digits(std::size_t count) {
        if (pos + count > text.size()) {
            return std::unexpected(make_error(Code::BadHeader, "value is too short"));
        }
        std::int64_t value = 0;
        for (std::size_t index = 0; index < count; ++index) {
            const char symbol = text[pos + index];
            if (symbol < '0' || symbol > '9') {
                return std::unexpected(make_error(Code::BadHeader, "value carries a non digit"));
            }
            value = value * 10 + (symbol - '0');
        }
        pos += count;
        return value;
    }
};

Result<void> parse_time_of_day(Cursor& cursor, std::int64_t& seconds,
                               std::int64_t& micros) {
    auto hour = cursor.take_digits(2);
    if (!hour) return std::unexpected(hour.error());
    if (!cursor.take(':')) {
        return std::unexpected(make_error(Code::BadHeader, "time is not HH:MM:SS"));
    }
    auto minute = cursor.take_digits(2);
    if (!minute) return std::unexpected(minute.error());
    if (!cursor.take(':')) {
        return std::unexpected(make_error(Code::BadHeader, "time is not HH:MM:SS"));
    }
    auto second = cursor.take_digits(2);
    if (!second) return std::unexpected(second.error());
    if (*hour > 23 || *minute > 59 || *second > 60) {
        return std::unexpected(make_error(Code::BadHeader, "time is out of range"));
    }
    seconds = *hour * 3'600 + *minute * 60 + *second;
    micros = 0;
    if (cursor.take('.')) {
        std::int64_t scale = 100'000;
        std::size_t digits = 0;
        while (!cursor.done() && cursor.text[cursor.pos] >= '0' &&
               cursor.text[cursor.pos] <= '9') {
            if (digits < 6) {
                micros += (cursor.text[cursor.pos] - '0') * scale;
                scale /= 10;
                ++digits;
            }
            ++cursor.pos;
        }
        if (digits == 0) {
            return std::unexpected(make_error(Code::BadHeader, "time has an empty fraction"));
        }
    }
    return {};
}

Result<void> parse_date(Cursor& cursor, std::int64_t& days) {
    auto year = cursor.take_digits(4);
    if (!year) return std::unexpected(year.error());
    if (!cursor.take('-')) {
        return std::unexpected(make_error(Code::BadHeader, "date is not YYYY-MM-DD"));
    }
    auto month = cursor.take_digits(2);
    if (!month) return std::unexpected(month.error());
    if (!cursor.take('-')) {
        return std::unexpected(make_error(Code::BadHeader, "date is not YYYY-MM-DD"));
    }
    auto day = cursor.take_digits(2);
    if (!day) return std::unexpected(day.error());
    if (*month < 1 || *month > 12 || *day < 1 || *day > 31) {
        return std::unexpected(make_error(Code::BadHeader, "date is out of range"));
    }
    days = days_from_civil(static_cast<int>(*year), static_cast<unsigned>(*month),
                           static_cast<unsigned>(*day));
    return {};
}

Result<std::int64_t> parse_timestamp(std::string_view text, std::uint8_t unit,
                                     const std::string &timezone) {
  Cursor cursor{text, 0};
  std::int64_t days = 0;
  auto date = parse_date(cursor, days);
  if (!date)
    return std::unexpected(date.error());
  if (!cursor.take('T') && !cursor.take(' ')) {
    return std::unexpected(
        make_error(Code::BadHeader, "timestamp is not ISO 8601"));
  }
  std::int64_t seconds = 0;
  std::int64_t micros = 0;
  auto time = parse_time_of_day(cursor, seconds, micros);
  if (!time)
    return std::unexpected(time.error());
  if (!cursor.done()) {
    if (cursor.take('Z')) {
      // accepted only for a UTC column
      if (timezone != "UTC") {
        return std::unexpected(make_error(
            Code::BadHeader, "timestamp carries a timezone the column lacks"));
      }
    } else if (cursor.take('+')) {
      auto hour = cursor.take_digits(2);
      if (!hour)
        return std::unexpected(hour.error());
      (void)cursor.take(':');
      auto minute = cursor.take_digits(2);
      if (!minute)
        return std::unexpected(minute.error());
      if (timezone != "UTC" || *hour != 0 || *minute != 0) {
        return std::unexpected(
            make_error(Code::Unsupported,
                       "json lane accepts only an empty or UTC timezone"));
      }
    } else {
      return std::unexpected(
          make_error(Code::BadHeader, "timestamp has a trailing suffix"));
    }
    if (!cursor.done()) {
      return std::unexpected(
          make_error(Code::BadHeader, "timestamp has a trailing suffix"));
    }
  } else if (!timezone.empty()) {
    return std::unexpected(
        make_error(Code::BadHeader, "timestamp lacks the +00:00 offset"));
  }
  const std::int64_t total = days * 86'400 + seconds;
  switch (unit) {
  case 0:
    return total;
  case 1:
    return total * 1'000 + micros / 1'000;
  case 2:
    return total * 1'000'000 + micros;
  default:
    return total * 1'000'000'000 + micros * 1'000;
  }
}

const JsonValue* tagged_value(const JsonValue& value, const char* tag) {
    if (!value.is_object()) return nullptr;
    const JsonValue* name = value.find("$");
    if (!name || name->kind() != JsonValue::Kind::String) return nullptr;
    if (name->as_string() != tag) return nullptr;
    return value.find("v");
}

bool fits_signed(std::int64_t value, std::uint16_t bits) noexcept {
    switch (bits) {
        case 8: return value >= -128 && value <= 127;
        case 16: return value >= -32'768 && value <= 32'767;
        case 32: return value >= -2'147'483'648LL && value <= 2'147'483'647LL;
        default: return true;
    }
}

bool fits_unsigned(std::uint64_t value, std::uint16_t bits) noexcept {
    switch (bits) {
        case 8: return value <= 255;
        case 16: return value <= 65'535;
        case 32: return value <= 4'294'967'295ull;
        default: return true;
    }
}

Result<void> decode_value(const Field& field, const JsonValue& value,
                          ColumnBuilder& builder, std::size_t row) {
    const Type& type = field.type;
    if (value.is_null() && type.kind != Type::Kind::Null) {
        builder.append_null();
        return {};
    }
    switch (type.kind) {
        case Type::Kind::Null:
            if (!value.is_null()) {
                return std::unexpected(bad_row(field.name, row, "is not null"));
            }
            builder.append_null();
            return {};
        case Type::Kind::Bool:
            if (value.kind() != JsonValue::Kind::Bool) {
                return std::unexpected(bad_row(field.name, row, "is not a boolean"));
            }
            builder.append_bool(value.as_bool());
            return {};
        case Type::Kind::Int: {
            if (value.kind() != JsonValue::Kind::Number || !value.is_integer()) {
                return std::unexpected(bad_row(field.name, row, "is not an integer"));
            }
            if (!type.is_signed) {
                if (value.is_unsigned()) {
                    if (!fits_unsigned(value.as_uint(), type.bit_width)) {
                        return std::unexpected(bad_row(field.name, row, "overflows"));
                    }
                    builder.append_uint(value.as_uint());
                    return {};
                }
                if (value.as_int() < 0 ||
                    !fits_unsigned(static_cast<std::uint64_t>(value.as_int()),
                                   type.bit_width)) {
                    return std::unexpected(bad_row(field.name, row, "overflows"));
                }
                builder.append_uint(static_cast<std::uint64_t>(value.as_int()));
                return {};
            }
            const std::int64_t raw =
                value.is_unsigned() ? static_cast<std::int64_t>(value.as_uint())
                                    : value.as_int();
            if (!fits_signed(raw, type.bit_width)) {
                return std::unexpected(bad_row(field.name, row, "overflows"));
            }
            builder.append_int(raw);
            return {};
        }
        case Type::Kind::Float: {
            if (value.kind() != JsonValue::Kind::Number) {
                return std::unexpected(bad_row(field.name, row, "is not a number"));
            }
            const double raw =
                value.is_integer()
                    ? (value.is_unsigned() ? static_cast<double>(value.as_uint())
                                           : static_cast<double>(value.as_int()))
                    : value.as_number();
            builder.append_double(raw);
            return {};
        }
        case Type::Kind::Utf8:
        case Type::Kind::LargeUtf8:
            if (value.kind() != JsonValue::Kind::String) {
                return std::unexpected(bad_row(field.name, row, "is not a string"));
            }
            builder.append_bytes(std::span<const std::byte>(
                reinterpret_cast<const std::byte*>(value.as_string().data()),
                value.as_string().size()));
            return {};
        case Type::Kind::Binary:
        case Type::Kind::LargeBinary:
        case Type::Kind::FixedSizeBinary: {
            const JsonValue* raw = tagged_value(value, "bin");
            if (!raw || raw->kind() != JsonValue::Kind::String) {
                return std::unexpected(bad_row(field.name, row, "is not a binary tag"));
            }
            auto bytes = base64_decode(raw->as_string());
            if (!bytes) {
                return std::unexpected(bad_row(field.name, row, "has invalid base64"));
            }
            builder.append_bytes(*bytes);
            return {};
        }
        case Type::Kind::Decimal: {
            const JsonValue* raw = tagged_value(value, "dec");
            if (!raw || raw->kind() != JsonValue::Kind::String) {
                return std::unexpected(bad_row(field.name, row, "is not a decimal tag"));
            }
            auto bytes = detail::decimal128_from_text(raw->as_string(), type.scale);
            if (!bytes) {
                return std::unexpected(bad_row(field.name, row, "is not a decimal128"));
            }
            builder.append_decimal(*bytes);
            return {};
        }
        case Type::Kind::Date: {
            const JsonValue* raw = tagged_value(value, "date");
            if (!raw || raw->kind() != JsonValue::Kind::String) {
                return std::unexpected(bad_row(field.name, row, "is not a date tag"));
            }
            Cursor cursor{raw->as_string(), 0};
            std::int64_t days = 0;
            auto parsed = parse_date(cursor, days);
            if (!parsed || !cursor.done()) {
                return std::unexpected(bad_row(field.name, row, "is not a date"));
            }
            if (type.unit == 0) {
                builder.append_int(days);
            } else {
                builder.append_int(days * 86'400'000);
            }
            return {};
        }
        case Type::Kind::Time: {
            const JsonValue* raw = tagged_value(value, "time");
            if (!raw || raw->kind() != JsonValue::Kind::String) {
                return std::unexpected(bad_row(field.name, row, "is not a time tag"));
            }
            Cursor cursor{raw->as_string(), 0};
            std::int64_t seconds = 0;
            std::int64_t micros = 0;
            auto parsed = parse_time_of_day(cursor, seconds, micros);
            if (!parsed || !cursor.done()) {
                return std::unexpected(bad_row(field.name, row, "is not a time"));
            }
            switch (type.unit) {
                case 0: builder.append_int(seconds); break;
                case 1: builder.append_int(seconds * 1'000 + micros / 1'000); break;
                case 2: builder.append_int(seconds * 1'000'000 + micros); break;
                default: builder.append_int(seconds * 1'000'000'000 + micros * 1'000); break;
            }
            return {};
        }
        case Type::Kind::Timestamp: {
            const JsonValue* raw = tagged_value(value, "ts");
            if (!raw || raw->kind() != JsonValue::Kind::String) {
                return std::unexpected(bad_row(field.name, row, "is not a timestamp tag"));
            }
            auto parsed =
                parse_timestamp(raw->as_string(), type.unit, type.timezone);
            if (!parsed) {
                return std::unexpected(bad_row(field.name, row, "is not a timestamp"));
            }
            builder.append_int(*parsed);
            return {};
        }
        case Type::Kind::Duration: {
            const JsonValue* raw = tagged_value(value, "dur");
            if (!raw || raw->kind() != JsonValue::Kind::Number) {
                return std::unexpected(bad_row(field.name, row, "is not a duration tag"));
            }
            const double seconds = raw->is_integer()
                                       ? static_cast<double>(raw->as_int())
                                       : raw->as_number();
            double multiplier = 1.0;
            switch (type.unit) {
                case 0: multiplier = 1.0; break;
                case 1: multiplier = 1'000.0; break;
                case 2: multiplier = 1'000'000.0; break;
                default: multiplier = 1'000'000'000.0; break;
            }
            builder.append_int(static_cast<std::int64_t>(
                std::llround(seconds * multiplier)));
            return {};
        }
    }
    return std::unexpected(make_error(Code::Unsupported, "unknown type"));
}

Result<RecordBatch> decode_json_payload_slow(const Schema &schema,
                                             std::string_view payload) {
  for (const Field &field : schema.fields) {
    if (!field.type.json_supported()) {
      return std::unexpected(make_error(
          Code::Unsupported, "json lane cannot decode " + field.type.name()));
    }
  }
  std::vector<ColumnBuilder> builders;
  builders.reserve(schema.fields.size());
  for (const Field &field : schema.fields) {
    builders.emplace_back(field.type);
  }
  std::size_t rows = 0;
  std::size_t start = 0;
  while (start < payload.size()) {
    const std::size_t end = payload.find('\n', start);
    const std::size_t stop =
        end == std::string_view::npos ? payload.size() : end;
    const std::string_view line = payload.substr(start, stop - start);
    start = stop + 1;
    if (line.empty())
      continue;
    if (line.size() > kMaxLineBytes) {
      return std::unexpected(
          make_error(Code::Limit,
                     "payload line exceeds " + std::to_string(kMaxLineBytes)));
    }
    auto parsed = json_parse(line);
    if (!parsed)
      return std::unexpected(parsed.error());
    if (!parsed->is_object()) {
      return std::unexpected(
          make_error(Code::BadHeader, "payload row is not a JSON object"));
    }
    for (const Field &field : schema.fields) {
      if (parsed->find(field.name) == nullptr) {
        return std::unexpected(make_error(
            Code::BadHeader, "row is missing column '" + field.name + "'"));
      }
    }
    for (const auto &[key, item] : parsed->fields()) {
      (void)item;
      bool known = false;
      for (const Field &field : schema.fields) {
        if (field.name == key)
          known = true;
      }
      if (!known) {
        return std::unexpected(make_error(
            Code::BadHeader, "row carries unknown column '" + key + "'"));
      }
    }
    for (std::size_t index = 0; index < schema.fields.size(); ++index) {
      const Field &field = schema.fields[index];
      const JsonValue *value = parsed->find(field.name);
      auto result = decode_value(field, *value, builders[index], rows);
      if (!result)
        return std::unexpected(result.error());
    }
    ++rows;
  }
  RecordBatch batch;
  batch.schema = schema;
  batch.columns.reserve(builders.size());
  for (auto &builder : builders) {
    batch.columns.push_back(builder.finish());
  }
  return batch;
}
} // namespace

namespace {

struct ByteSpan {
  const char *begin = nullptr;
  const char *end = nullptr;
  [[nodiscard]] std::string_view view() const noexcept {
    return std::string_view(begin, static_cast<std::size_t>(end - begin));
  }
};

enum class SpanStatus { Ok, Fallback, Fail };

struct SpanOutcome {
  SpanStatus status = SpanStatus::Ok;
  Error error{};
};

bool is_json_ws(char c) noexcept {
  return c == ' ' || c == '\t' || c == '\n' || c == '\r';
}

void skip_json_ws(const char *&p, const char *end) noexcept {
  while (p < end && is_json_ws(*p))
    ++p;
}

bool has_json_prefix(const char *p, const char *end,
                     std::string_view word) noexcept {
  return static_cast<std::size_t>(end - p) >= word.size() &&
         std::memcmp(p, word.data(), word.size()) == 0;
}

const char *scan_json_string(const char *p, const char *end) noexcept {
  ++p;
  while (p < end) {
    const unsigned char byte = static_cast<unsigned char>(*p);
    if (byte == '"')
      return p + 1;
    if (byte == '\\') {
      if (p + 1 >= end)
        return nullptr;
      p += 2;
      continue;
    }
    if (byte < 0x20)
      return nullptr;
    ++p;
  }
  return nullptr;
}

const char *scan_json_number(const char *p, const char *end) noexcept {
  if (p < end && *p == '-')
    ++p;
  if (p >= end)
    return nullptr;
  if (*p == '0') {
    ++p;
  } else if (*p >= '1' && *p <= '9') {
    ++p;
    while (p < end && *p >= '0' && *p <= '9')
      ++p;
  } else {
    return nullptr;
  }
  if (p < end && *p == '.') {
    ++p;
    if (p >= end || *p < '0' || *p > '9')
      return nullptr;
    while (p < end && *p >= '0' && *p <= '9')
      ++p;
  }
  if (p < end && (*p == 'e' || *p == 'E')) {
    ++p;
    if (p < end && (*p == '+' || *p == '-'))
      ++p;
    if (p >= end || *p < '0' || *p > '9')
      return nullptr;
    while (p < end && *p >= '0' && *p <= '9')
      ++p;
  }
  return p;
}

const char *scan_json_value(const char *p, const char *end) noexcept {
  if (p >= end)
    return nullptr;
  const char first = *p;
  switch (first) {
  case '"':
    return scan_json_string(p, end);
  case '{':
  case '[': {
    int depth = 0;
    const char *cursor = p;
    while (cursor < end) {
      const char c = *cursor;
      if (c == '"') {
        cursor = scan_json_string(cursor, end);
        if (cursor == nullptr)
          return nullptr;
        continue;
      }
      if (c == '{' || c == '[') {
        ++depth;
      } else if (c == '}' || c == ']') {
        --depth;
        if (depth == 0)
          return cursor + 1;
      }
      ++cursor;
    }
    return nullptr;
  }
  case 't':
    return has_json_prefix(p, end, "true") ? p + 4 : nullptr;
  case 'f':
    return has_json_prefix(p, end, "false") ? p + 5 : nullptr;
  case 'n':
    return has_json_prefix(p, end, "null") ? p + 4 : nullptr;
  case 'N':
    return has_json_prefix(p, end, "NaN") ? p + 3 : nullptr;
  case 'I':
    return has_json_prefix(p, end, "Infinity") ? p + 8 : nullptr;
  case '-':
    if (has_json_prefix(p, end, "-Infinity"))
      return p + 9;
    return scan_json_number(p, end);
  default:
    if (first >= '0' && first <= '9')
      return scan_json_number(p, end);
    return nullptr;
  }
}

void append_utf8_code(std::string &out, std::uint32_t code) {
  if (code <= 0x7F) {
    out.push_back(static_cast<char>(code));
  } else if (code <= 0x7FF) {
    out.push_back(static_cast<char>(0xC0 | (code >> 6)));
    out.push_back(static_cast<char>(0x80 | (code & 0x3F)));
  } else if (code <= 0xFFFF) {
    out.push_back(static_cast<char>(0xE0 | (code >> 12)));
    out.push_back(static_cast<char>(0x80 | ((code >> 6) & 0x3F)));
    out.push_back(static_cast<char>(0x80 | (code & 0x3F)));
  } else {
    out.push_back(static_cast<char>(0xF0 | (code >> 18)));
    out.push_back(static_cast<char>(0x80 | ((code >> 12) & 0x3F)));
    out.push_back(static_cast<char>(0x80 | ((code >> 6) & 0x3F)));
    out.push_back(static_cast<char>(0x80 | (code & 0x3F)));
  }
}

bool read_hex4(const char *p, const char *end, std::uint32_t &code,
               const char *&next) {
  if (end - p < 4)
    return false;
  std::uint32_t value = 0;
  for (std::size_t index = 0; index < 4; ++index) {
    const char c = p[index];
    std::uint32_t digit = 0;
    if (c >= '0' && c <= '9') {
      digit = static_cast<std::uint32_t>(c - '0');
    } else if (c >= 'a' && c <= 'f') {
      digit = static_cast<std::uint32_t>(c - 'a' + 10);
    } else if (c >= 'A' && c <= 'F') {
      digit = static_cast<std::uint32_t>(c - 'A' + 10);
    } else {
      return false;
    }
    value = (value << 4) | digit;
  }
  code = value;
  next = p + 4;
  return true;
}

// Decodes a JSON string token, quotes included. Returns a slice of the token
// when it has no escapes and uses `scratch` otherwise. Returns false when the
// token needs the slow path (invalid escape or control byte).
bool decode_json_string_token(std::string_view token, std::string &scratch,
                              std::string_view &out) {
  if (token.size() < 2 || token.front() != '"' || token.back() != '"')
    return false;
  const std::string_view body = token.substr(1, token.size() - 2);
  if (body.find('\\') == std::string_view::npos) {
    out = body;
    return true;
  }
  scratch.clear();
  const char *p = body.data();
  const char *end = p + body.size();
  while (p < end) {
    const char c = *p++;
    if (c != '\\') {
      if (static_cast<unsigned char>(c) < 0x20)
        return false;
      scratch.push_back(c);
      continue;
    }
    if (p >= end)
      return false;
    const char escape = *p++;
    switch (escape) {
    case '"':
      scratch.push_back('"');
      break;
    case '\\':
      scratch.push_back('\\');
      break;
    case '/':
      scratch.push_back('/');
      break;
    case 'b':
      scratch.push_back('\b');
      break;
    case 'f':
      scratch.push_back('\f');
      break;
    case 'n':
      scratch.push_back('\n');
      break;
    case 'r':
      scratch.push_back('\r');
      break;
    case 't':
      scratch.push_back('\t');
      break;
    case 'u': {
      std::uint32_t code = 0;
      const char *next = nullptr;
      if (!read_hex4(p, end, code, next))
        return false;
      p = next;
      if (code >= 0xD800 && code <= 0xDBFF) {
        if (end - p < 2 || p[0] != '\\' || p[1] != 'u')
          return false;
        p += 2;
        std::uint32_t low = 0;
        if (!read_hex4(p, end, low, next) || low < 0xDC00 || low > 0xDFFF) {
          return false;
        }
        p = next;
        code = 0x10000 + ((code - 0xD800) << 10) + (low - 0xDC00);
      } else if (code >= 0xDC00 && code <= 0xDFFF) {
        return false;
      }
      append_utf8_code(scratch, code);
      break;
    }
    default:
      return false;
    }
  }
  out = scratch;
  return true;
}

// Splits {"$":"<tag>","v":<value>} into the tag text and the value token.
// Returns false for any other shape so the slow path deals with it.
bool split_tagged(std::string_view token, std::string_view &tag,
                  std::string_view &value) {
  if (token.size() < 2 || token.front() != '{' || token.back() != '}')
    return false;
  const char *p = token.data() + 1;
  const char *end = token.data() + token.size() - 1;
  bool have_tag = false;
  bool have_value = false;
  for (;;) {
    skip_json_ws(p, end);
    if (p >= end)
      break;
    if (*p != '"')
      return false;
    const char *key_end = scan_json_string(p, end);
    if (key_end == nullptr)
      return false;
    const std::string_view key(p + 1,
                               static_cast<std::size_t>(key_end - p - 2));
    if (key.find('\\') != std::string_view::npos)
      return false;
    p = key_end;
    skip_json_ws(p, end);
    if (p >= end || *p != ':')
      return false;
    ++p;
    skip_json_ws(p, end);
    if (key == "$") {
      if (have_tag || p >= end || *p != '"')
        return false;
      const char *tag_end = scan_json_string(p, end);
      if (tag_end == nullptr)
        return false;
      const std::string_view raw(p + 1,
                                 static_cast<std::size_t>(tag_end - p - 2));
      if (raw.find('\\') != std::string_view::npos)
        return false;
      tag = raw;
      have_tag = true;
      p = tag_end;
    } else if (key == "v") {
      if (have_value)
        return false;
      const char *value_end = scan_json_value(p, end);
      if (value_end == nullptr)
        return false;
      value = std::string_view(p, static_cast<std::size_t>(value_end - p));
      have_value = true;
      p = value_end;
    } else {
      return false;
    }
    skip_json_ws(p, end);
    if (p >= end)
      break;
    if (*p != ',')
      return false;
    ++p;
  }
  return have_tag && have_value;
}

SpanOutcome span_fail(const Field &field, std::size_t row, const char *what) {
  SpanOutcome outcome;
  outcome.status = SpanStatus::Fail;
  outcome.error = bad_row(field.name, row, what);
  return outcome;
}

SpanOutcome span_fallback() {
  SpanOutcome outcome;
  outcome.status = SpanStatus::Fallback;
  return outcome;
}

SpanOutcome decode_span_value(const Field &field, std::string_view token,
                              ColumnBuilder &builder, std::size_t row,
                              std::string &scratch) {
  const Type &type = field.type;
  if (token == "null" && type.kind != Type::Kind::Null) {
    builder.append_null();
    return {};
  }
  switch (type.kind) {
  case Type::Kind::Null:
    if (token != "null")
      return span_fail(field, row, "is not null");
    builder.append_null();
    return {};
  case Type::Kind::Bool:
    if (token == "true") {
      builder.append_bool(true);
      return {};
    }
    if (token == "false") {
      builder.append_bool(false);
      return {};
    }
    return span_fail(field, row, "is not a boolean");
  case Type::Kind::Int: {
    std::int64_t raw = 0;
    const auto parsed =
        std::from_chars(token.data(), token.data() + token.size(), raw);
    if (parsed.ec != std::errc{} || parsed.ptr != token.data() + token.size()) {
      return span_fail(field, row, "is not an integer");
    }
    if (!type.is_signed) {
      if (raw < 0 ||
          !fits_unsigned(static_cast<std::uint64_t>(raw), type.bit_width)) {
        return span_fail(field, row, "overflows");
      }
      builder.append_uint(static_cast<std::uint64_t>(raw));
      return {};
    }
    if (!fits_signed(raw, type.bit_width))
      return span_fail(field, row, "overflows");
    builder.append_int(raw);
    return {};
  }
  case Type::Kind::Float: {
    if (token == "NaN") {
      builder.append_double(std::numeric_limits<double>::quiet_NaN());
      return {};
    }
    if (token == "Infinity") {
      builder.append_double(std::numeric_limits<double>::infinity());
      return {};
    }
    if (token == "-Infinity") {
      builder.append_double(-std::numeric_limits<double>::infinity());
      return {};
    }
    std::int64_t raw = 0;
    const auto as_int =
        std::from_chars(token.data(), token.data() + token.size(), raw);
    if (as_int.ec == std::errc{} && as_int.ptr == token.data() + token.size()) {
      builder.append_double(static_cast<double>(raw));
      return {};
    }
    double number = 0.0;
    const auto as_double =
        std::from_chars(token.data(), token.data() + token.size(), number);
    if (as_double.ec != std::errc{} ||
        as_double.ptr != token.data() + token.size()) {
      return span_fallback();
    }
    builder.append_double(number);
    return {};
  }
  case Type::Kind::Utf8:
  case Type::Kind::LargeUtf8: {
    if (token.empty() || token.front() != '"') {
      return span_fail(field, row, "is not a string");
    }
    std::string_view text;
    if (!decode_json_string_token(token, scratch, text))
      return span_fallback();
    builder.append_bytes(std::span<const std::byte>(
        reinterpret_cast<const std::byte *>(text.data()), text.size()));
    return {};
  }
  case Type::Kind::Binary:
  case Type::Kind::LargeBinary:
  case Type::Kind::FixedSizeBinary: {
    std::string_view tag;
    std::string_view value_token;
    if (!split_tagged(token, tag, value_token))
      return span_fallback();
    if (tag != "bin" || value_token.empty() || value_token.front() != '"') {
      return span_fail(field, row, "is not a binary tag");
    }
    std::string_view text;
    if (!decode_json_string_token(value_token, scratch, text))
      return span_fallback();
    auto bytes = base64_decode(text);
    if (!bytes)
      return span_fail(field, row, "has invalid base64");
    builder.append_bytes(*bytes);
    return {};
  }
  case Type::Kind::Decimal: {
    std::string_view tag;
    std::string_view value_token;
    if (!split_tagged(token, tag, value_token))
      return span_fallback();
    if (tag != "dec" || value_token.empty() || value_token.front() != '"') {
      return span_fail(field, row, "is not a decimal tag");
    }
    std::string_view text;
    if (!decode_json_string_token(value_token, scratch, text))
      return span_fallback();
    auto bytes = detail::decimal128_from_text(text, type.scale);
    if (!bytes)
      return span_fail(field, row, "is not a decimal128");
    builder.append_decimal(*bytes);
    return {};
  }
  case Type::Kind::Date: {
    std::string_view tag;
    std::string_view value_token;
    if (!split_tagged(token, tag, value_token))
      return span_fallback();
    if (tag != "date" || value_token.empty() || value_token.front() != '"') {
      return span_fail(field, row, "is not a date tag");
    }
    std::string_view text;
    if (!decode_json_string_token(value_token, scratch, text))
      return span_fallback();
    Cursor cursor{text, 0};
    std::int64_t days = 0;
    auto parsed = parse_date(cursor, days);
    if (!parsed || !cursor.done())
      return span_fail(field, row, "is not a date");
    if (type.unit == 0) {
      builder.append_int(days);
    } else {
      builder.append_int(days * 86'400'000);
    }
    return {};
  }
  case Type::Kind::Time: {
    std::string_view tag;
    std::string_view value_token;
    if (!split_tagged(token, tag, value_token))
      return span_fallback();
    if (tag != "time" || value_token.empty() || value_token.front() != '"') {
      return span_fail(field, row, "is not a time tag");
    }
    std::string_view text;
    if (!decode_json_string_token(value_token, scratch, text))
      return span_fallback();
    Cursor cursor{text, 0};
    std::int64_t seconds = 0;
    std::int64_t micros = 0;
    auto parsed = parse_time_of_day(cursor, seconds, micros);
    if (!parsed || !cursor.done())
      return span_fail(field, row, "is not a time");
    switch (type.unit) {
    case 0:
      builder.append_int(seconds);
      break;
    case 1:
      builder.append_int(seconds * 1'000 + micros / 1'000);
      break;
    case 2:
      builder.append_int(seconds * 1'000'000 + micros);
      break;
    default:
      builder.append_int(seconds * 1'000'000'000 + micros * 1'000);
      break;
    }
    return {};
  }
  case Type::Kind::Timestamp: {
    std::string_view tag;
    std::string_view value_token;
    if (!split_tagged(token, tag, value_token))
      return span_fallback();
    if (tag != "ts" || value_token.empty() || value_token.front() != '"') {
      return span_fail(field, row, "is not a timestamp tag");
    }
    std::string_view text;
    if (!decode_json_string_token(value_token, scratch, text))
      return span_fallback();
    auto parsed = parse_timestamp(text, type.unit, type.timezone);
    if (!parsed)
      return span_fail(field, row, "is not a timestamp");
    builder.append_int(*parsed);
    return {};
  }
  case Type::Kind::Duration: {
    std::string_view tag;
    std::string_view value_token;
    if (!split_tagged(token, tag, value_token))
      return span_fallback();
    if (tag != "dur")
      return span_fail(field, row, "is not a duration tag");
    if (value_token.empty() || value_token.front() == '"') {
      return span_fail(field, row, "is not a duration tag");
    }
    double seconds = 0.0;
    std::int64_t raw = 0;
    const auto as_int = std::from_chars(
        value_token.data(), value_token.data() + value_token.size(), raw);
    if (as_int.ec == std::errc{} &&
        as_int.ptr == value_token.data() + value_token.size()) {
      seconds = static_cast<double>(raw);
    } else {
      double number = 0.0;
      const auto as_double = std::from_chars(
          value_token.data(), value_token.data() + value_token.size(), number);
      if (as_double.ec != std::errc{} ||
          as_double.ptr != value_token.data() + value_token.size()) {
        return span_fallback();
      }
      seconds = number;
    }
    double multiplier = 1.0;
    switch (type.unit) {
    case 0:
      multiplier = 1.0;
      break;
    case 1:
      multiplier = 1'000.0;
      break;
    case 2:
      multiplier = 1'000'000.0;
      break;
    default:
      multiplier = 1'000'000'000.0;
      break;
    }
    builder.append_int(
        static_cast<std::int64_t>(std::llround(seconds * multiplier)));
    return {};
  }
  }
  return span_fallback();
}

bool scan_json_row(std::string_view line, const Schema &schema,
                   std::vector<ByteSpan> &spans,
                   std::vector<unsigned char> &seen) {
  const std::size_t ncols = schema.fields.size();
  std::fill(seen.begin(), seen.end(), 0);
  const char *p = line.data();
  const char *end = line.data() + line.size();
  skip_json_ws(p, end);
  if (p >= end || *p != '{')
    return false;
  ++p;
  skip_json_ws(p, end);
  if (p < end && *p == '}') {
    ++p;
  } else {
    for (;;) {
      skip_json_ws(p, end);
      if (p >= end || *p != '"')
        return false;
      const char *key_end = scan_json_string(p, end);
      if (key_end == nullptr)
        return false;
      const std::string_view key(p + 1,
                                 static_cast<std::size_t>(key_end - p - 2));
      if (key.find('\\') != std::string_view::npos)
        return false;
      p = key_end;
      skip_json_ws(p, end);
      if (p >= end || *p != ':')
        return false;
      ++p;
      skip_json_ws(p, end);
      std::size_t index = ncols;
      for (std::size_t candidate = 0; candidate < ncols; ++candidate) {
        if (std::string_view(schema.fields[candidate].name) == key) {
          index = candidate;
          break;
        }
      }
      if (index == ncols || seen[index] != 0)
        return false;
      const char *value_end = scan_json_value(p, end);
      if (value_end == nullptr)
        return false;
      spans[index] = ByteSpan{p, value_end};
      seen[index] = 1;
      p = value_end;
      skip_json_ws(p, end);
      if (p >= end)
        return false;
      if (*p == ',') {
        ++p;
        continue;
      }
      if (*p == '}') {
        ++p;
        break;
      }
      return false;
    }
  }
  skip_json_ws(p, end);
  if (p != end)
    return false;
  for (std::size_t index = 0; index < ncols; ++index) {
    if (seen[index] == 0)
      return false;
  }
  return true;
}

Result<RecordBatch> decode_json_payload(const Schema &schema,
                                        std::string_view payload) {
  for (const Field &field : schema.fields) {
    if (!field.type.json_supported()) {
      return std::unexpected(make_error(
          Code::Unsupported, "json lane cannot decode " + field.type.name()));
    }
  }
  const std::size_t ncols = schema.fields.size();
  std::vector<ColumnBuilder> builders;
  builders.reserve(ncols);
  for (const Field &field : schema.fields)
    builders.emplace_back(field.type);
  std::vector<ByteSpan> spans(ncols);
  std::vector<unsigned char> seen(ncols, 0);
  std::string scratch;
  std::size_t rows = 0;
  std::size_t start = 0;
  while (start < payload.size()) {
    const std::size_t end = payload.find('\n', start);
    const std::size_t stop =
        end == std::string_view::npos ? payload.size() : end;
    const std::string_view line = payload.substr(start, stop - start);
    start = stop + 1;
    if (line.empty())
      continue;
    if (line.size() > kMaxLineBytes) {
      return std::unexpected(
          make_error(Code::Limit,
                     "payload line exceeds " + std::to_string(kMaxLineBytes)));
    }
    if (!scan_json_row(line, schema, spans, seen)) {
      return decode_json_payload_slow(schema, payload);
    }
    for (std::size_t index = 0; index < ncols; ++index) {
      SpanOutcome outcome =
          decode_span_value(schema.fields[index], spans[index].view(),
                            builders[index], rows, scratch);
      if (outcome.status == SpanStatus::Fallback) {
        return decode_json_payload_slow(schema, payload);
      }
      if (outcome.status == SpanStatus::Fail) {
        return std::unexpected(outcome.error);
      }
    }
    ++rows;
  }
  RecordBatch batch;
  batch.schema = schema;
  batch.columns.reserve(builders.size());
  for (auto &builder : builders)
    batch.columns.push_back(builder.finish());
  return batch;
}

} // namespace

Result<Frame> detail::encode_json_lane(const RecordBatch& batch) {
    auto valid = validate_batch(batch);
    if (!valid) return std::unexpected(valid.error());
    auto payload = encode_json_payload(batch);
    if (!payload) return std::unexpected(payload.error());
    auto schema_message = encode_schema_message(batch.schema);
    if (!schema_message) return std::unexpected(schema_message.error());

    Frame frame;
    frame.lane = LaneId::Json;
    frame.payload.resize(payload->size());
    if (!payload->empty()) {
        std::memcpy(frame.payload.data(), payload->data(), payload->size());
    }
    frame.rows = static_cast<std::uint64_t>(batch.rows());
    frame.uncompressed_len = frame.payload.size();
    frame.flags = 0;
    JsonValue header = JsonValue::make_object();
    header.set("schema", JsonValue(base64_encode(*schema_message)));
    header.set("ncols", JsonValue(static_cast<std::int64_t>(batch.schema.fields.size())));
    header.set("producer",
               JsonValue(std::string("arrowlane-cpp/") + arrowlane::kVersion));
    header.set("media_type", JsonValue(std::string("application/x-ndjson")));
    frame.header = std::move(header);
    return frame;
}

Result<RecordBatch> detail::decode_json_lane(const Frame& frame,
                                             std::size_t max_uncompressed) {
    if (frame.uncompressed_len != frame.payload.size()) {
        return std::unexpected(make_error(
            Code::Frame, "frame declares a different uncompressed length"));
    }
    if (frame.payload.size() > max_uncompressed) {
        return std::unexpected(make_error(
            Code::OversizeFrame, "payload " + std::to_string(frame.payload.size()) +
                                     " exceeds " + std::to_string(max_uncompressed)));
    }
    const JsonValue* schema_value = frame.header.find("schema");
    if (!schema_value || schema_value->kind() != JsonValue::Kind::String) {
        return std::unexpected(make_error(Code::BadHeader, "header carries no schema"));
    }
    auto bytes = base64_decode(schema_value->as_string());
    if (!bytes) {
        return std::unexpected(make_error(Code::BadHeader,
                                          "schema is not valid base64"));
    }
    auto schema = decode_schema_message(*bytes);
    if (!schema) return std::unexpected(schema.error());
    const std::string_view payload(
        reinterpret_cast<const char *>(frame.payload.data()),
        frame.payload.size());
    auto batch = decode_json_payload(*schema, payload);
    if (!batch) return std::unexpected(batch.error());
    if (static_cast<std::uint64_t>(batch->rows()) != frame.rows) {
        return std::unexpected(make_error(Code::Frame,
                                          "frame rows do not match the payload"));
    }
    return batch;
}


}
