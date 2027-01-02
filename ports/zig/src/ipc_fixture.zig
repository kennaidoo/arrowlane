//! Fixture-scoped eight-column Arrow IPC lane.
//!
//! The schema is the pinned 480 byte canonical message. The record-batch
//! metadata is a 504 byte template with 8 field nodes and 18 buffer descriptors
//! patched from the computed body layout. The body is the canonical fixture:
//! id, nullable name, score, ok, date32, decimal128(9,2), timestamp(us, UTC)
//! and binary.

const std = @import("std");
const base64 = @import("base64.zig");
const fixture_ipc_template = @import("fixture_ipc_template.zig");
const fixture_schema = @import("fixture_schema.zig");
const frame = @import("frame.zig");
const schema_general = @import("schema_general.zig");

pub const Error = error{
    BadStream,
    BadSchema,
    BadFrame,
    BadHeader,
    OutOfMemory,
};

pub const producer = "arrowlane-zig/0.3.1";
pub const schema_bytes = 480;
pub const metadata_bytes = 504;
pub const node_count = 8;
pub const buffer_count = 18;
pub const node_offset = 376;
pub const buffer_offset = 80;
pub const stride = 16;

const continuation = [_]u8{ 0xff, 0xff, 0xff, 0xff };
const eos = [_]u8{ 0xff, 0xff, 0xff, 0xff, 0x00, 0x00, 0x00, 0x00 };
const date_base: i32 = 20454;
const timestamp_micros: i64 = 1_793_188_800_000_000;

pub const Summary = struct {
    rows: u64,
    lane: []const u8,
};

const Plan = struct {
    offsets: [buffer_count]usize,
    lengths: [buffer_count]usize,
    body_len: usize,
    name_nulls: u64,
};

fn align8(value: usize) usize {
    return (value + 7) & ~@as(usize, 7);
}

fn decimalDigits(value: usize) usize {
    var v = value;
    var digits: usize = 1;
    while (v >= 10) : (v /= 10) digits += 1;
    return digits;
}

fn nameLength(index: usize) usize {
    if (index % 7 == 0) return 0;
    return 4 + decimalDigits(index);
}

fn plan(start: usize, rows: usize) Plan {
    var result = Plan{
        .offsets = undefined,
        .lengths = undefined,
        .body_len = 0,
        .name_nulls = 0,
    };
    var position: usize = 0;
    const en = rows * 8;
    const name_validity = (rows + 7) / 8;
    var name_data: usize = 0;
    for (start..start + rows) |index| {
        if (index % 7 == 0) result.name_nulls += 1;
        name_data += nameLength(index);
    }

    result.offsets[0] = 0;
    result.lengths[0] = 0;
    result.offsets[1] = position;
    result.lengths[1] = en;
    position += en;

    result.offsets[2] = position;
    result.lengths[2] = name_validity;
    position = align8(position + name_validity);

    result.offsets[3] = position;
    result.lengths[3] = (rows + 1) * 4;
    position = align8(position + result.lengths[3]);

    result.offsets[4] = position;
    result.lengths[4] = name_data;
    position = align8(position + name_data);

    result.offsets[5] = position;
    result.lengths[5] = 0;
    result.offsets[6] = position;
    result.lengths[6] = en;
    position = align8(position + en);

    const bool_len = (rows + 7) / 8;
    result.offsets[7] = position;
    result.lengths[7] = 0;
    result.offsets[8] = position;
    result.lengths[8] = bool_len;
    position = align8(position + bool_len);

    result.offsets[9] = position;
    result.lengths[9] = 0;
    result.offsets[10] = position;
    result.lengths[10] = rows * 4;
    position = align8(position + result.lengths[10]);

    result.offsets[11] = position;
    result.lengths[11] = 0;
    result.offsets[12] = position;
    result.lengths[12] = rows * 16;
    position = align8(position + result.lengths[12]);

    result.offsets[13] = position;
    result.lengths[13] = 0;
    result.offsets[14] = position;
    result.lengths[14] = en;
    position = align8(position + en);

    result.offsets[15] = position;
    result.lengths[15] = 0;
    result.offsets[16] = position;
    result.lengths[16] = (rows + 1) * 4;
    position = align8(position + result.lengths[16]);

    result.offsets[17] = position;
    result.lengths[17] = rows * 3;
    position = align8(position + result.lengths[17]);

    result.body_len = position;
    return result;
}

fn getU32(in: []const u8) u32 {
    return @as(u32, in[0]) |
        (@as(u32, in[1]) << 8) |
        (@as(u32, in[2]) << 16) |
        (@as(u32, in[3]) << 24);
}

fn getU64(in: []const u8) u64 {
    var out: u64 = 0;
    for (in[0..8], 0..) |byte, index| {
        out |= @as(u64, byte) << @intCast(index * 8);
    }
    return out;
}

fn schemaBytes(allocator: std.mem.Allocator) Error![]u8 {
    return base64.decode(allocator, fixture_schema.schema_b64) catch |err| switch (err) {
        error.OutOfMemory => error.OutOfMemory,
        error.InvalidBase64 => error.BadSchema,
    };
}

fn writeDecimal(out: []u8, value: usize) usize {
    var buffer: [20]u8 = undefined;
    var cursor = buffer.len;
    var remaining = value;
    if (remaining == 0) {
        out[0] = '0';
        return 1;
    }
    while (remaining > 0) {
        cursor -= 1;
        buffer[cursor] = '0' + @as(u8, @intCast(remaining % 10));
        remaining /= 10;
    }
    const count = buffer.len - cursor;
    @memcpy(out[0..count], buffer[cursor..]);
    return count;
}

fn writeNameData(body: []u8, body_offset: usize, row_start: usize, rows: usize) void {
    var offset: usize = 0;
    for (row_start..row_start + rows) |index| {
        if (index % 7 == 0) continue;
        @memcpy(body[body_offset + offset ..][0..4], "row-");
        offset += 4;
        offset += writeDecimal(body[body_offset + offset ..], index);
    }
}

fn fillBody(body: []u8, values: Plan, row_start: usize, rows: usize) void {
    const name_offsets = body[values.offsets[3] .. values.offsets[3] + values.lengths[3]];
    var name_offset: u32 = 0;
    frame.putU32(name_offsets[0..4], 0);
    for (0..rows) |index| {
        const absolute = row_start + index;
        if (absolute % 7 != 0) name_offset += @intCast(nameLength(absolute));
        frame.putU32(name_offsets[(index + 1) * 4 ..][0..4], name_offset);
    }
    writeNameData(body, values.offsets[4], row_start, rows);

    for (0..rows) |index| {
        const absolute = row_start + index;
        frame.putU64(body[values.offsets[1] + index * 8 ..][0..8], @intCast(absolute));
        const score = @as(f64, @floatFromInt(absolute)) / 3.0;
        frame.putU64(body[values.offsets[6] + index * 8 ..][0..8], @bitCast(score));
        frame.putU64(body[values.offsets[14] + index * 8 ..][0..8], @bitCast(timestamp_micros));
        frame.putU32(body[values.offsets[10] + index * 4 ..][0..4], @intCast(date_base + @as(i32, @intCast(absolute % 28))));
        const amount_offset = values.offsets[12] + index * 16;
        @memset(body[amount_offset .. amount_offset + 16], 0);
        frame.putU64(body[amount_offset .. amount_offset + 8], 1234);
        frame.putU32(body[values.offsets[16] + index * 4 ..][0..4], @intCast(index * 3));
        const blob_offset = values.offsets[17] + index * 3;
        body[blob_offset] = 0;
        body[blob_offset + 1] = 1;
        body[blob_offset + 2] = 2;
    }
    frame.putU32(body[values.offsets[16] + rows * 4 ..][0..4], @intCast(rows * 3));

    if (values.lengths[2] > 0) {
        for (0..rows) |index| {
            const absolute = row_start + index;
            if (absolute % 7 != 0) body[values.offsets[2] + index / 8] |= @as(u8, 1) << @intCast(index % 8);
        }
    }
    if (values.lengths[8] > 0) {
        for (0..rows) |index| {
            const absolute = row_start + index;
            if (absolute % 2 == 0) body[values.offsets[8] + index / 8] |= @as(u8, 1) << @intCast(index % 8);
        }
    }
}

fn headerFor(allocator: std.mem.Allocator, chunk: ?frame.ChunkInfo) Error![]u8 {
    if (chunk) |info| {
        info.validate() catch return error.BadFrame;
        return std.fmt.allocPrint(
            allocator,
            "{{\"chunk\":{{\"id\":\"{s}\",\"index\":{d},\"last\":{s}}},\"media_type\":\"application/vnd.apache.arrow.stream\",\"ncols\":8,\"producer\":\"{s}\",\"schema\":\"{s}\"}}",
            .{ info.id, info.index, if (info.last) "true" else "false", producer, fixture_schema.schema_b64 },
        ) catch return error.OutOfMemory;
    }
    return std.fmt.allocPrint(
        allocator,
        "{{\"media_type\":\"application/vnd.apache.arrow.stream\",\"ncols\":8,\"producer\":\"{s}\",\"schema\":\"{s}\"}}",
        .{ producer, fixture_schema.schema_b64 },
    ) catch return error.OutOfMemory;
}

pub fn encodeSample(allocator: std.mem.Allocator, rows: usize) Error![]u8 {
    return encodeRange(allocator, 0, rows);
}

pub fn encodeRange(allocator: std.mem.Allocator, start: usize, rows: usize) Error![]u8 {
    const schema = try schemaBytes(allocator);
    defer allocator.free(schema);
    if (schema.len != schema_bytes) return error.BadSchema;

    const values = plan(start, rows);
    const total = schema.len + 8 + metadata_bytes + values.body_len + eos.len;
    const out = allocator.alloc(u8, total) catch return error.OutOfMemory;
    errdefer allocator.free(out);
    @memset(out, 0);

    @memcpy(out[0..schema.len], schema);
    @memcpy(out[schema.len .. schema.len + 4], &continuation);
    frame.putU32(out[schema.len + 4 .. schema.len + 8], metadata_bytes);
    const meta_start = schema.len + 8;
    @memcpy(out[meta_start .. meta_start + metadata_bytes], &fixture_ipc_template.record_batch_template);
    const meta = out[meta_start .. meta_start + metadata_bytes];
    frame.putU64(meta[32..40], @intCast(values.body_len));
    frame.putU64(meta[64..72], @intCast(rows));
    for (0..node_count) |index| {
        frame.putU64(meta[node_offset + index * stride ..][0..8], @intCast(rows));
        frame.putU64(meta[node_offset + index * stride + 8 ..][0..8], if (index == 1) values.name_nulls else 0);
    }
    for (0..buffer_count) |index| {
        frame.putU64(meta[buffer_offset + index * stride ..][0..8], @intCast(values.offsets[index]));
        frame.putU64(meta[buffer_offset + index * stride + 8 ..][0..8], @intCast(values.lengths[index]));
    }

    const body_start = meta_start + metadata_bytes;
    fillBody(out[body_start .. body_start + values.body_len], values, start, rows);
    @memcpy(out[body_start + values.body_len ..][0..eos.len], &eos);
    return out;
}

pub fn validate(allocator: std.mem.Allocator, raw: []const u8) Error!Summary {
    return validateRange(allocator, raw, 0);
}

pub fn validateRange(allocator: std.mem.Allocator, raw: []const u8, start: usize) Error!Summary {
    const schema = try schemaBytes(allocator);
    defer allocator.free(schema);
    if (raw.len < schema.len + 8 + metadata_bytes + eos.len) return error.BadStream;
    if (!std.mem.eql(u8, raw[0..schema.len], schema)) return error.BadSchema;
    if (!std.mem.eql(u8, raw[schema.len .. schema.len + 4], &continuation)) return error.BadStream;
    if (getU32(raw[schema.len + 4 .. schema.len + 8]) != metadata_bytes) return error.BadStream;
    const meta_start = schema.len + 8;
    const meta = raw[meta_start .. meta_start + metadata_bytes];
    const body_len: usize = @intCast(getU64(meta[32..40]));
    const rows: usize = @intCast(getU64(meta[64..72]));
    if (rows > std.math.maxInt(usize) / 16) return error.BadStream;
    const values = plan(start, rows);
    if (body_len != values.body_len) return error.BadStream;
    if (raw.len != meta_start + metadata_bytes + body_len + eos.len) return error.BadStream;
    if (!std.mem.eql(u8, raw[meta_start + metadata_bytes + body_len ..][0..eos.len], &eos)) return error.BadStream;
    for (0..node_count) |index| {
        if (getU64(meta[node_offset + index * stride ..][0..8]) != rows) return error.BadStream;
        const expected_null: u64 = if (index == 1) values.name_nulls else 0;
        if (getU64(meta[node_offset + index * stride + 8 ..][0..8]) != expected_null) return error.BadStream;
    }
    for (0..buffer_count) |index| {
        if (getU64(meta[buffer_offset + index * stride ..][0..8]) != values.offsets[index]) return error.BadStream;
        if (getU64(meta[buffer_offset + index * stride + 8 ..][0..8]) != values.lengths[index]) return error.BadStream;
    }
    return .{ .rows = @intCast(rows), .lane = "ipc" };
}

fn gU16(buffer: []const u8, position: usize) ?u16 {
    if (position + 2 > buffer.len) return null;
    return @as(u16, buffer[position]) | (@as(u16, buffer[position + 1]) << 8);
}

fn gU32(buffer: []const u8, position: usize) ?u32 {
    if (position + 4 > buffer.len) return null;
    return @as(u32, buffer[position]) |
        (@as(u32, buffer[position + 1]) << 8) |
        (@as(u32, buffer[position + 2]) << 16) |
        (@as(u32, buffer[position + 3]) << 24);
}

fn gI64(buffer: []const u8, position: usize) ?i64 {
    if (position + 8 > buffer.len) return null;
    var value: u64 = 0;
    for (0..8) |index| {
        value |= @as(u64, buffer[position + index]) << @intCast(index * 8);
    }
    return @bitCast(value);
}

fn fbFieldPosition(buffer: []const u8, table: usize, index: usize) ?usize {
    const raw_offset = gU32(buffer, table) orelse return null;
    const signed_offset: i32 = @bitCast(raw_offset);
    const vtable_signed: i64 = @as(i64, @intCast(table)) - signed_offset;
    if (vtable_signed < 0) return null;
    const vtable: usize = @intCast(vtable_signed);
    const length = gU16(buffer, vtable) orelse return null;
    if (length < 4 + index * 2 + 2) return null;
    const field = gU16(buffer, vtable + 4 + index * 2) orelse return null;
    if (field == 0) return null;
    return table + field;
}

fn fbOffsetTarget(buffer: []const u8, table: usize, index: usize) ?usize {
    const field = fbFieldPosition(buffer, table, index) orelse return null;
    const relative = gU32(buffer, field) orelse return null;
    if (relative == 0) return null;
    return field + relative;
}

/// Validate an Arrow IPC stream written by another producer for the canonical
/// fixture schema. Reads the schema message and the record batch metadata
/// from their flatbuffers instead of the pinned zig template.
pub fn validateGeneral(allocator: std.mem.Allocator, raw: []const u8) Error!Summary {
    if (raw.len < 8) return error.BadStream;
    const schema_len: usize = gU32(raw, 4) orelse return error.BadStream;
    if (8 + schema_len > raw.len) return error.BadStream;
    const parsed_schema = schema_general.parse(allocator, raw[0 .. 8 + schema_len]) catch |err| switch (err) {
        error.OutOfMemory => return error.OutOfMemory,
        else => return error.BadSchema,
    };
    defer allocator.free(parsed_schema.fields);
    if (!schema_general.matchesFixture(parsed_schema)) return error.BadSchema;
    const fields_total = parsed_schema.fields.len;
    var expected_buffers: usize = 0;
    for (parsed_schema.fields) |field| {
        expected_buffers += 2;
        switch (field.data_type) {
            .utf8, .large_utf8, .binary, .large_binary => expected_buffers += 1,
            else => {},
        }
    }

    const position: usize = 8 + schema_len;
    if (position + 8 > raw.len) return error.BadStream;
    if (gU32(raw, position) != 0xffffffff) return error.BadStream;
    const metadata_len: usize = gU32(raw, position + 4) orelse return error.BadStream;
    if (metadata_len < 8 or position + 8 + metadata_len > raw.len) return error.BadStream;
    const message = raw[position + 8 .. position + 8 + metadata_len];

    const root = gU32(message, 0) orelse return error.BadFrame;
    if (root >= message.len) return error.BadFrame;
    const header_type_position = fbFieldPosition(message, root, 1) orelse return error.BadFrame;
    if (header_type_position >= message.len) return error.BadFrame;
    if (message[header_type_position] != 3) return error.BadFrame;
    const batch = fbOffsetTarget(message, root, 2) orelse return error.BadFrame;
    const body_length_position = fbFieldPosition(message, root, 3) orelse return error.BadFrame;
    const body_length_value = gI64(message, body_length_position) orelse return error.BadFrame;
    if (body_length_value < 0) return error.BadFrame;
    const body_len: usize = @intCast(body_length_value);

    const rows_position = fbFieldPosition(message, batch, 0) orelse return error.BadFrame;
    const rows_value = gI64(message, rows_position) orelse return error.BadFrame;
    if (rows_value < 0) return error.BadFrame;
    const rows: u64 = @intCast(rows_value);

    const nodes = fbOffsetTarget(message, batch, 1) orelse return error.BadFrame;
    const nodes_total = gU32(message, nodes) orelse return error.BadFrame;
    if (nodes_total != fields_total) return error.BadFrame;
    if (nodes + 4 + nodes_total * 16 > message.len) return error.BadFrame;
    for (0..nodes_total) |index| {
        const length = gI64(message, nodes + 4 + index * 16) orelse return error.BadFrame;
        const null_count = gI64(message, nodes + 12 + index * 16) orelse return error.BadFrame;
        if (length < 0 or @as(u64, @intCast(length)) != rows) return error.BadFrame;
        if (null_count < 0 or @as(u64, @intCast(null_count)) > rows) return error.BadFrame;
    }

    if (fbFieldPosition(message, batch, 3) != null) return error.BadFrame;
    const buffers = fbOffsetTarget(message, batch, 2) orelse return error.BadFrame;
    const buffers_total = gU32(message, buffers) orelse return error.BadFrame;
    if (buffers_total != expected_buffers) return error.BadFrame;
    if (buffers + 4 + buffers_total * 16 > message.len) return error.BadFrame;
    for (0..buffers_total) |index| {
        const offset = gI64(message, buffers + 4 + index * 16) orelse return error.BadFrame;
        const length = gI64(message, buffers + 12 + index * 16) orelse return error.BadFrame;
        if (offset < 0 or length < 0) return error.BadFrame;
        if (@as(u64, @intCast(offset)) + @as(u64, @intCast(length)) > body_len) return error.BadFrame;
    }

    const body_start = position + 8 + metadata_len;
    if (raw.len != body_start + body_len + eos.len) return error.BadStream;
    if (!std.mem.eql(u8, raw[body_start + body_len ..][0..eos.len], &eos)) return error.BadStream;
    return .{ .rows = rows, .lane = "ipc" };
}

pub fn encodeFrame(allocator: std.mem.Allocator, rows: usize) Error![]u8 {
    return encodeFrameRange(allocator, 0, rows, null);
}

pub fn encodeFrameRange(allocator: std.mem.Allocator, start: usize, rows: usize, chunk: ?frame.ChunkInfo) Error![]u8 {
    const raw = try encodeRange(allocator, start, rows);
    defer allocator.free(raw);
    const header = try headerFor(allocator, chunk);
    defer allocator.free(header);
    return frame.encode(allocator, .{
        .lane_id = 2,
        .header_json = header,
        .payload = raw,
        .rows = @intCast(rows),
        .uncompressed_len = raw.len,
    }, .{}) catch |err| switch (err) {
        error.OutOfMemory => error.OutOfMemory,
        else => error.BadFrame,
    };
}

pub fn decodeFrame(allocator: std.mem.Allocator, wire: []const u8) Error!Summary {
    return decodeFrameAt(allocator, wire, 0);
}

pub fn decodeFrameAt(allocator: std.mem.Allocator, wire: []const u8, start: usize) Error!Summary {
    const parsed = frame.decode(allocator, wire, .{}) catch return error.BadFrame;
    if (parsed.lane_id != 2) return error.BadFrame;
    if (parsed.uncompressed_len != parsed.payload.len) return error.BadFrame;
    var header = std.json.parseFromSlice(std.json.Value, allocator, parsed.header_json, .{}) catch return error.BadHeader;
    defer header.deinit();
    const object = switch (header.value) {
        .object => |value| value,
        else => return error.BadHeader,
    };
    const ncols_value = object.get("ncols") orelse return error.BadHeader;
    const ncols: u64 = switch (ncols_value) {
        .integer => |value| @intCast(value),
        else => return error.BadHeader,
    };
    if (ncols != 8) return error.BadHeader;
    const schema_value = object.get("schema") orelse return error.BadHeader;
    const schema_text = switch (schema_value) {
        .string => |value| value,
        else => return error.BadHeader,
    };
    if (std.mem.eql(u8, schema_text, fixture_schema.schema_b64)) {
        const summary = validateRange(allocator, parsed.payload, start) catch |err| switch (err) {
            error.OutOfMemory => return error.OutOfMemory,
            error.BadSchema => return error.BadSchema,
            else => return error.BadFrame,
        };
        if (summary.rows != parsed.rows) return error.BadFrame;
        return summary;
    }
    if (!schema_general.matchesFixtureText(allocator, schema_text)) return error.BadSchema;
    const summary = validateGeneral(allocator, parsed.payload) catch |err| switch (err) {
        error.OutOfMemory => return error.OutOfMemory,
        error.BadSchema => return error.BadSchema,
        else => return error.BadFrame,
    };
    if (summary.rows != parsed.rows) return error.BadFrame;
    return summary;
}

/// Check the frame envelope and schema without assuming the exact body padding.
/// Accepts padded buffers.
pub fn summaryFrame(allocator: std.mem.Allocator, wire: []const u8) Error!Summary {
    const parsed = frame.decode(allocator, wire, .{}) catch return error.BadFrame;
    if (parsed.lane_id != 2) return error.BadFrame;
    if (parsed.uncompressed_len != parsed.payload.len) return error.BadFrame;
    var header = std.json.parseFromSlice(std.json.Value, allocator, parsed.header_json, .{}) catch return error.BadHeader;
    defer header.deinit();
    const object = switch (header.value) {
        .object => |value| value,
        else => return error.BadHeader,
    };
    const ncols_value = object.get("ncols") orelse return error.BadHeader;
    const ncols: u64 = switch (ncols_value) {
        .integer => |value| @intCast(value),
        else => return error.BadHeader,
    };
    if (ncols != 8) return error.BadHeader;
    const schema_value = object.get("schema") orelse return error.BadHeader;
    const schema_text = switch (schema_value) {
        .string => |value| value,
        else => return error.BadHeader,
    };
    if (!std.mem.eql(u8, schema_text, fixture_schema.schema_b64) and
        !schema_general.matchesFixtureText(allocator, schema_text)) return error.BadSchema;
    return .{ .rows = parsed.rows, .lane = "ipc" };
}

test "fixture ipc body plan for seven rows" {
    const values = plan(0, 7);
    try std.testing.expectEqual(@as(usize, 0), values.offsets[0]);
    try std.testing.expectEqual(@as(usize, 56), values.offsets[2]);
    try std.testing.expectEqual(@as(usize, 1), values.lengths[2]);
    try std.testing.expectEqual(@as(usize, 64), values.offsets[3]);
    try std.testing.expectEqual(@as(usize, 32), values.lengths[3]);
    try std.testing.expectEqual(@as(usize, 96), values.offsets[4]);
    try std.testing.expectEqual(@as(usize, 30), values.lengths[4]);
    try std.testing.expectEqual(@as(usize, 448), values.body_len);
    try std.testing.expectEqual(@as(u64, 1), values.name_nulls);
}

test "fixture schema counts match the pinned template" {
    var expected: usize = 0;
    for (schema_general.fixture_fields) |field| {
        expected += 2;
        switch (field.data_type) {
            .utf8, .large_utf8, .binary, .large_binary => expected += 1,
            else => {},
        }
    }
    try std.testing.expectEqual(node_count, schema_general.fixture_fields.len);
    try std.testing.expectEqual(buffer_count, expected);
}

test "general ipc validation reads the canonical stream" {
    const allocator = std.testing.allocator;
    const raw = try encodeSample(allocator, 7);
    defer allocator.free(raw);
    const summary = try validateGeneral(allocator, raw);
    try std.testing.expectEqual(@as(u64, 7), summary.rows);
    try std.testing.expectEqualStrings("ipc", summary.lane);
}

test "fixture ipc round trip shape" {
    const allocator = std.testing.allocator;
    const raw = try encodeSample(allocator, 7);
    defer allocator.free(raw);
    try std.testing.expectEqual(@as(usize, 1448), raw.len);
    const summary = try validate(allocator, raw);
    try std.testing.expectEqual(@as(u64, 7), summary.rows);
    try std.testing.expectEqualStrings("ipc", summary.lane);
}

test "fixture ipc frame round trip shape" {
    const allocator = std.testing.allocator;
    const wire = try encodeFrame(allocator, 500);
    defer allocator.free(wire);
    const summary = try decodeFrame(allocator, wire);
    try std.testing.expectEqual(@as(u64, 500), summary.rows);
}

test "decimal writer covers zero, single digit and multiple digits" {
    var buffer: [20]u8 = undefined;
    try std.testing.expectEqual(@as(usize, 1), writeDecimal(&buffer, 0));
    try std.testing.expectEqualStrings("0", buffer[0..1]);
    try std.testing.expectEqual(@as(usize, 1), writeDecimal(&buffer, 7));
    try std.testing.expectEqualStrings("7", buffer[0..1]);
    try std.testing.expectEqual(@as(usize, 3), writeDecimal(&buffer, 123));
    try std.testing.expectEqualStrings("123", buffer[0..3]);
}
