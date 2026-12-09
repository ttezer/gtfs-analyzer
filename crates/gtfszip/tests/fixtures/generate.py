#!/usr/bin/env python3
"""Generate small deterministic ZIP reference fixtures for gtfszip development."""

from __future__ import annotations

import base64
import json
import struct
import sys
import zlib
import zipfile
from pathlib import Path


HERE = Path(__file__).resolve().parent
UTF8_FLAG = 1 << 11
DESCRIPTOR_FLAG = 1 << 3
ZIP64_EXTRA_ID = 0x0001
DESCRIPTOR_SIGNATURE = 0x08074B50


def extra_field(tag: int, data: bytes) -> bytes:
    return struct.pack("<HH", tag, len(data)) + data


def raw_deflate(data: bytes, strategy: int = zlib.Z_DEFAULT_STRATEGY) -> bytes:
    compressor = zlib.compressobj(
        level=6,
        method=zlib.DEFLATED,
        wbits=-15,
        memLevel=8,
        strategy=strategy,
    )
    return compressor.compress(data) + compressor.flush()


def crc32_patch(prefix: bytes, target_crc: int) -> bytes:
    """Return a four-byte suffix that makes prefix + suffix have target_crc."""
    zero_crc = zlib.crc32(prefix + bytes(4)) & 0xFFFFFFFF
    basis: dict[int, tuple[int, int]] = {}
    for bit in range(32):
        suffix = (1 << bit).to_bytes(4, "little")
        value = (zlib.crc32(prefix + suffix) & 0xFFFFFFFF) ^ zero_crc
        combination = 1 << bit
        while value:
            pivot = value.bit_length() - 1
            if pivot not in basis:
                basis[pivot] = (value, combination)
                break
            value ^= basis[pivot][0]
            combination ^= basis[pivot][1]

    value = target_crc ^ zero_crc
    combination = 0
    while value:
        pivot = value.bit_length() - 1
        if pivot not in basis:
            raise ValueError("CRC32 suffix transform was not invertible")
        value ^= basis[pivot][0]
        combination ^= basis[pivot][1]
    return combination.to_bytes(4, "little")


def zip_entry(
    name: str,
    data: bytes,
    *,
    method: int = zipfile.ZIP_DEFLATED,
    descriptor: str | None = None,
    descriptor_zip64: bool = False,
    local_zip64: bool = False,
    central_zip64: bool = False,
    encrypted: bool = False,
    local_flags_xor: int = 0,
    central_crc_xor: int = 0,
    declared_crc_xor: int = 0,
    compressed_override: bytes | None = None,
) -> dict[str, object]:
    name_bytes = name.encode("utf-8")
    crc = zlib.crc32(data) & 0xFFFFFFFF
    declared_crc = crc ^ declared_crc_xor
    if method == zipfile.ZIP_STORED:
        compressed = data
    elif method == zipfile.ZIP_DEFLATED:
        compressed = raw_deflate(data)
    else:
        compressed = data
    if compressed_override is not None:
        compressed = compressed_override

    uses_descriptor = descriptor is not None
    flags = UTF8_FLAG | (DESCRIPTOR_FLAG if uses_descriptor else 0) | (1 if encrypted else 0)
    needed = 45 if (local_zip64 or central_zip64 or descriptor_zip64) else 20

    local_extra = b""
    local_csize = len(compressed)
    local_usize = len(data)
    local_crc = declared_crc
    if uses_descriptor:
        local_csize = local_usize = local_crc = 0
    if local_zip64:
        local_csize = local_usize = 0xFFFFFFFF
        local_zip64_values = (0, 0) if uses_descriptor else (len(data), len(compressed))
        local_extra = extra_field(ZIP64_EXTRA_ID, struct.pack("<QQ", *local_zip64_values))
    local_flags = flags ^ local_flags_xor
    local_header = struct.pack(
        "<IHHHHHIIIHH",
        0x04034B50,
        needed,
        local_flags,
        method,
        0,
        0,
        local_crc,
        local_csize,
        local_usize,
        len(name_bytes),
        len(local_extra),
    ) + name_bytes + local_extra

    descriptor_bytes = b""
    if uses_descriptor:
        if descriptor_zip64:
            descriptor_body = struct.pack("<IQQ", declared_crc, len(compressed), len(data))
        else:
            descriptor_body = struct.pack("<III", declared_crc, len(compressed), len(data))
        if descriptor == "signed":
            descriptor_bytes = struct.pack("<I", DESCRIPTOR_SIGNATURE) + descriptor_body
        elif descriptor == "unsigned":
            descriptor_bytes = descriptor_body
        else:
            raise ValueError(f"unsupported descriptor variant: {descriptor}")

    central_extra = b""
    central_csize = len(compressed)
    central_usize = len(data)
    if central_zip64:
        central_csize = central_usize = 0xFFFFFFFF
        central_extra = extra_field(ZIP64_EXTRA_ID, struct.pack("<QQ", len(data), len(compressed)))
    central_crc = declared_crc ^ central_crc_xor
    record = {
        "name": name_bytes,
        "data": data,
        "compressed": compressed,
        "method": method,
        "flags": flags,
        "needed": needed,
        "crc": central_crc,
        "csize": central_csize,
        "usize": central_usize,
        "extra": central_extra,
        "external_attr": ((0o40755 << 16) | 0x10) if name.endswith("/") else 0,
        "local": local_header + compressed + descriptor_bytes,
    }
    return record


def build_zip(
    entries: list[dict[str, object]],
    *,
    central_order: list[int] | None = None,
    zip64_eocd: bool = False,
    zip64_classic_fields: bool = False,
    eocd_count_override: int | None = None,
    eocd_size_delta: int = 0,
    fake_eocd_in_comment: bool = False,
    central_offset_override: int | None = None,
    comment: bytes = b"",
    trailing: bytes = b"",
) -> bytes:
    local_area = bytearray()
    offsets: list[int] = []
    for entry in entries:
        offsets.append(len(local_area))
        local_area.extend(entry["local"])

    order = central_order if central_order is not None else list(range(len(entries)))
    central = bytearray()
    for index in order:
        entry = entries[index]
        name = entry["name"]
        offset = offsets[index]
        if central_offset_override is not None:
            offset = central_offset_override
        central.extend(
            struct.pack(
                "<IHHHHHHIIIHHHHHII",
                0x02014B50,
                0x031E,
                entry["needed"],
                entry["flags"],
                entry["method"],
                0,
                0,
                entry["crc"],
                entry["csize"],
                entry["usize"],
                len(name),
                len(entry["extra"]),
                0,
                0,
                0,
                entry["external_attr"],
                offset,
            )
            + name
            + entry["extra"]
        )

    cd_offset = len(local_area)
    cd_size = len(central)
    archive = bytearray(local_area + central)
    count = len(entries) if eocd_count_override is None else eocd_count_override
    if zip64_eocd:
        zip64_offset = len(archive)
        archive.extend(
            struct.pack(
                "<IQHHIIQQQQ",
                0x06064B50,
                44,
                45,
                45,
                0,
                0,
                len(entries),
                len(entries),
                cd_size,
                cd_offset,
            )
        )
        archive.extend(struct.pack("<IIQI", 0x07064B50, 0, zip64_offset, 1))
        if zip64_classic_fields:
            eocd_count_disk = eocd_count_total = count
            eocd_cd_size = cd_size
            eocd_cd_offset = cd_offset
        else:
            eocd_count_disk = eocd_count_total = 0xFFFF
            eocd_cd_size = eocd_cd_offset = 0xFFFFFFFF
    else:
        eocd_count_disk = eocd_count_total = count
        eocd_cd_size = cd_size + eocd_size_delta
        eocd_cd_offset = cd_offset
    if fake_eocd_in_comment:
        comment = b"note: PK\x05\x06" + bytes(24)
    archive.extend(
        struct.pack(
            "<IHHHHIIH",
            0x06054B50,
            0,
            0,
            eocd_count_disk,
            eocd_count_total,
            eocd_cd_size,
            eocd_cd_offset,
            len(comment),
        )
    )
    archive.extend(comment)
    archive.extend(trailing)
    return bytes(archive)


def write_zip(name: str, entries: list[dict[str, object]], **kwargs: object) -> bytes:
    global LAST_ENTRIES
    central_order = kwargs.get("central_order")
    ordered_entries = entries if central_order is None else [entries[index] for index in central_order]
    LAST_ENTRIES = [
        {
            "name": entry["name"].decode("utf-8"),
            "method": entry["method"],
            "expected_uncompressed_base64": base64.b64encode(entry["data"]).decode("ascii"),
        }
        for entry in ordered_entries
    ]
    data = build_zip(entries, **kwargs)
    (HERE / name).write_bytes(data)
    return data


def fixed_zip64_local_extra() -> bytes:
    global LAST_ENTRIES
    data = b"small file with ZIP64 local sizes\n"
    info = zipfile.ZipInfo("local64.txt", date_time=(2020, 1, 2, 3, 4, 6))
    info.compress_type = zipfile.ZIP_STORED
    output = HERE / "zip64_local_extra_only.zip"
    with zipfile.ZipFile(output, "w", allowZip64=True) as archive:
        with archive.open(info, "w", force_zip64=True) as member:
            member.write(data)
    LAST_ENTRIES = [{
        "name": "local64.txt",
        "method": zipfile.ZIP_STORED,
        "expected_uncompressed_base64": base64.b64encode(data).decode("ascii"),
    }]
    return data


CASES: list[dict[str, object]] = []
LAST_ENTRIES: list[dict[str, object]] = []


def record_case(filename: str, category: str, purpose: str, expected: str, **extra: object) -> None:
    CASES.append({"file": filename, "category": category, "purpose": purpose, "expected": expected, "entries": LAST_ENTRIES.copy(), **extra})


def generate() -> None:
    global LAST_ENTRIES
    CASES.clear()
    LAST_ENTRIES = []
    stored = b"agency_id,agency_name\nA1,Example Transit\n"
    write_zip("stored.zip", [zip_entry("agency.txt", stored, method=zipfile.ZIP_STORED)])
    record_case("stored.zip", "valid", "Stored entry", "agency.txt bytes equal the manifest payload", entry="agency.txt")

    write_zip("empty_archive.zip", [])
    record_case("empty_archive.zip", "valid", "Valid ZIP archive with zero entries", "Archive opens and lists no entries")

    write_zip("zero_byte_entry.zip", [zip_entry("empty.txt", b"", method=zipfile.ZIP_STORED)])
    record_case("zero_byte_entry.zip", "valid", "Stored entry with zero uncompressed bytes", "empty.txt opens, produces zero bytes, and CRC finish succeeds", entry="empty.txt")

    write_zip(
        "encrypted_entry.zip",
        [zip_entry("private.txt", b"encrypted payload", method=zipfile.ZIP_STORED, encrypted=True)],
    )
    LAST_ENTRIES = [{
        "name": "private.txt",
        "method": zipfile.ZIP_STORED,
        "expected_uncompressed_base64": base64.b64encode(b"encrypted payload").decode("ascii"),
    }]
    record_case(
        "encrypted_entry.zip",
        "valid",
        "An encrypted non-GTFS entry does not prevent archive indexing",
        "Archive and entry list successfully; opening the encrypted entry returns an unsupported-entry error",
        expected_error={"kind": "Unsupported", "stage": "open"},
    )

    write_zip("directory_entry.zip", [zip_entry("wrapped/", b"", method=zipfile.ZIP_STORED)])
    record_case("directory_entry.zip", "valid", "Explicit directory entry", "wrapped/ is retained as a directory entry with no payload")

    fixed = b"1,2,3,4\n" * 128
    fixed_raw = raw_deflate(fixed, zlib.Z_FIXED)
    assert ((fixed_raw[0] >> 1) & 3) == 1
    write_zip("deflate_fixed.zip", [zip_entry("stops.txt", fixed, compressed_override=fixed_raw)])
    record_case("deflate_fixed.zip", "valid", "Fixed Huffman DEFLATE", "stops.txt bytes equal the manifest payload", entry="stops.txt")

    dynamic = b"".join(f"{i},{i % 73},{i % 17},stop_{i % 101},shape_{i % 31}\n".encode() for i in range(1200))
    dynamic_raw = raw_deflate(dynamic)
    assert ((dynamic_raw[0] >> 1) & 3) == 2
    write_zip("deflate_dynamic.zip", [zip_entry("stop_times.txt", dynamic, compressed_override=dynamic_raw)])
    record_case("deflate_dynamic.zip", "valid", "Dynamic Huffman DEFLATE", "stop_times.txt bytes equal the manifest payload", entry="stop_times.txt")

    for label, variant in (("signed", "signed"), ("unsigned", "unsigned")):
        filename = f"descriptor_classic_{label}.zip"
        write_zip(filename, [zip_entry("routes.txt", b"route_id,route_short_name\nR1,1\n", descriptor=variant)])
        record_case(filename, "valid", f"Classic data descriptor ({label})", "Entry reads and CRC finishes successfully")

        filename = f"descriptor_zip64_{label}.zip"
        write_zip(
            filename,
            [zip_entry("shapes.txt", b"shape_id,lat,lon,seq\nS1,1,2,1\n", descriptor=variant, descriptor_zip64=True, central_zip64=True)],
        )
        record_case(filename, "valid", f"ZIP64 descriptor ({label}), central-directory ZIP64 extra only", "ZIP64 descriptor matches central-directory CRC and 64-bit sizes")

    write_zip(
        "descriptor_zip64_local_hint.zip",
        [zip_entry(
            "shapes.txt",
            b"shape_id,lat,lon,seq\nS1,1,2,1\n",
            descriptor="signed",
            descriptor_zip64=True,
            local_zip64=True,
            central_zip64=True,
        )],
    )
    record_case(
        "descriptor_zip64_local_hint.zip",
        "valid",
        "ZIP64 descriptor with local and central ZIP64 extras",
        "Local ZIP64 hint prioritizes the signed 24-byte descriptor; CRC and 64-bit sizes match",
    )

    local_data = fixed_zip64_local_extra()
    record_case("zip64_local_extra_only.zip", "valid", "ZIP64 extra only in local header", "local ZIP64 size values parse; central sizes remain classic", entry="local64.txt")

    write_zip("zip64_eocd.zip", [zip_entry("agency.txt", stored, method=zipfile.ZIP_STORED)], zip64_eocd=True)
    record_case("zip64_eocd.zip", "valid", "ZIP64 EOCD and locator", "Archive opens and lists one entry")

    write_zip(
        "zip64_eocd_classic_fields_populated.zip",
        [zip_entry("agency.txt", stored, method=zipfile.ZIP_STORED)],
        zip64_eocd=True,
        zip64_classic_fields=True,
    )
    record_case(
        "zip64_eocd_classic_fields_populated.zip",
        "valid",
        "ZIP64 EOCD is present although classic EOCD fields are not sentinels",
        "ZIP64 values are used and agree with the populated classic fields",
    )

    write_zip(
        "zip64_eocd_classic_mismatch.zip",
        [zip_entry("agency.txt", stored, method=zipfile.ZIP_STORED)],
        zip64_eocd=True,
        zip64_classic_fields=True,
        eocd_count_override=2,
    )
    record_case(
        "zip64_eocd_classic_mismatch.zip",
        "invalid-archive",
        "Populated classic EOCD entry count disagrees with ZIP64 EOCD",
        "Err describing the mismatch between classic and ZIP64 end records",
        expected_error={"kind": "InvalidArchive", "stage": "index"},
    )

    bad_zip64_locator = bytearray(
        build_zip([zip_entry("agency.txt", stored, method=zipfile.ZIP_STORED)], zip64_eocd=True)
    )
    locator_at = bad_zip64_locator.rfind(b"PK\x06\x07")
    if locator_at < 0:
        raise AssertionError("ZIP64 locator was not emitted")
    struct.pack_into("<Q", bad_zip64_locator, locator_at + 8, 0xFFFFFFFFFFFFFFFF)
    (HERE / "zip64_locator_offset_out_of_range.zip").write_bytes(bad_zip64_locator)
    LAST_ENTRIES = [{
        "name": "agency.txt",
        "method": zipfile.ZIP_STORED,
        "expected_uncompressed_base64": base64.b64encode(stored).decode("ascii"),
    }]
    record_case(
        "zip64_locator_offset_out_of_range.zip",
        "invalid-archive",
        "ZIP64 locator contains an overflowing end-record offset",
        "Err before issuing a range request or panicking",
        expected_error={"kind": "InvalidArchive", "stage": "index"},
    )

    split_entries = [
        zip_entry("agency.txt", stored, method=zipfile.ZIP_STORED),
        zip_entry("routes.txt", b"route_id\nR1\n", method=zipfile.ZIP_STORED),
    ]
    split_data = write_zip("central_record_split.zip", split_entries)
    cd_start = len(split_entries[0]["local"]) + len(split_entries[1]["local"])
    record_case(
        "central_record_split.zip",
        "valid",
        "Central-directory record split across source responses",
        "Feed the central directory in chunks split at offsets 1, 7, 45, and 51; entry count and byte count match EOCD",
        central_directory_offset=cd_start,
        central_directory_size=len(split_data) - cd_start - 22,
        split_offsets=[1, 7, 45, 51],
    )

    comment_data = write_zip("eocd_signature_in_comment.zip", [zip_entry("agency.txt", stored, method=zipfile.ZIP_STORED)], fake_eocd_in_comment=True)
    record_case("eocd_signature_in_comment.zip", "valid", "EOCD signature bytes inside archive comment", "Select the EOCD whose comment ends exactly at EOF")

    # Bytes after the end record: web servers and upload forms append them (corpus run 48328651473:
    # 45 feeds, 1-45,584 bytes). The zip crate and Java's ZipFile accept such archives.
    agency_only = [zip_entry("agency.txt", stored, method=zipfile.ZIP_STORED)]
    write_zip("trailing_crlf.zip", agency_only, trailing=b"\r\n")
    record_case("trailing_crlf.zip", "valid", "Two bytes after the end record", "Archive opens; trailing bytes are ignored")
    html_tail = b"\r\n\r\n<!DOCTYPE html>\r\n<html><head><title>Download</title></head><body>" + b"x" * 600 + b"</body></html>\r\n"
    write_zip("trailing_html.zip", agency_only, trailing=html_tail)
    record_case("trailing_html.zip", "valid", "HTML page appended after the end record", "Archive opens; trailing bytes are ignored")
    write_zip("trailing_after_comment.zip", agency_only, comment=b"feed export", trailing=b"\x00\x00")
    record_case("trailing_after_comment.zip", "valid", "Bytes after a non-empty archive comment", "Archive opens; trailing bytes are ignored")
    write_zip("trailing_fake_eocd.zip", agency_only, trailing=b"\r\nPK\x05\x06" + bytes(18) + b"K\x05\x06" + bytes(19))
    record_case("trailing_fake_eocd.zip", "valid", "Zero-field and truncated end-record signatures after the real end record", "Select the end record whose central directory ends at it, not the later signatures")

    same = b"stop_id,stop_name\nS1,One\n"
    write_zip("duplicate_identical.zip", [zip_entry("stops.txt", same), zip_entry("stops.txt", same)])
    record_case("duplicate_identical.zip", "valid", "Identical duplicate entries", "Central-directory order is preserved; content comparison is Identical")

    left_prefix = b"collision-alpha"
    right_prefix = b"collision-bravo"
    left_collision = left_prefix + bytes(4)
    target_crc = zlib.crc32(left_collision) & 0xFFFFFFFF
    right_collision = right_prefix + crc32_patch(right_prefix, target_crc)
    assert len(left_collision) == len(right_collision)
    assert left_collision != right_collision
    assert zlib.crc32(left_collision) == zlib.crc32(right_collision)
    write_zip("duplicate_crc_collision.zip", [zip_entry("routes.txt", left_collision), zip_entry("routes.txt", right_collision)])
    record_case(
        "duplicate_crc_collision.zip",
        "valid",
        "Different duplicate payloads with equal size and CRC32",
        "Size and CRC match but byte comparison reports Different",
    )

    duplicate_entries = [zip_entry("routes.txt", b"physical first"), zip_entry("routes.txt", b"central first")]
    write_zip("duplicate_central_order.zip", duplicate_entries, central_order=[1, 0])
    record_case("duplicate_central_order.zip", "valid", "Central-directory order differs from local order", "The central-directory first copy is central first; comparison is Different")

    write_zip("nested_name_policy.zip", [zip_entry("inner.zip", b"not opened"), zip_entry("UPPER.ZIP", b"not opened")])
    record_case("nested_name_policy.zip", "valid", "Case-sensitive nested ZIP name rule", "inner.zip is signaled and skipped; UPPER.ZIP is not signaled")

    nested_dupes = [zip_entry("inner.zip", b"first"), zip_entry("inner.zip", b"second")]
    write_zip("nested_zip_duplicate.zip", nested_dupes)
    record_case("nested_zip_duplicate.zip", "valid", "Nested ZIP also belongs to duplicate group", "inner.zip is skipped for table lookup but duplicate comparison remains Different")

    write_zip("uppercase_nested_name.zip", [zip_entry("INNER.ZIP", b"not opened")])
    record_case("uppercase_nested_name.zip", "valid", "Uppercase .ZIP name", "No nested archive signal under the case-sensitive legacy rule")

    write_zip("subdirectory_txt.zip", [zip_entry("wrapped/stops.txt", b"stop_id\nS1\n")])
    record_case("subdirectory_txt.zip", "valid", "GTFS text entry under a subdirectory", "Name and path are preserved for ARC_024 policy")

    wrapped_feed = [
        ("feed/agency.txt", b"agency_id\nA1\n"),
        ("feed/stops.txt", b"stop_id\nS1\n"),
        ("feed/routes.txt", b"route_id\nR1\n"),
        ("feed/trips.txt", b"trip_id\nT1\n"),
        ("feed/stop_times.txt", b"trip_id\nT1\n"),
    ]
    wrapped_entries = [zip_entry(name, body, method=zipfile.ZIP_STORED) for name, body in wrapped_feed]
    write_zip("wrapped_feed.zip", wrapped_entries)
    LAST_ENTRIES = [
        {
            "name": name,
            "method": zipfile.ZIP_STORED,
            "expected_uncompressed_base64": base64.b64encode(body).decode("ascii"),
        }
        for name, body in wrapped_feed
    ]
    record_case(
        "wrapped_feed.zip",
        "valid",
        "All required GTFS tables inside one wrapper directory",
        "Detect feed/ as the wrapper root and expose its tables by exact logical names",
    )

    write_zip("unsafe_path.zip", [zip_entry("../stops.txt", b"stop_id\nS1\n")])
    record_case(
        "unsafe_path.zip",
        "valid",
        "Parent-directory path is identified without extraction",
        "Path policy marks the entry unsafe while retaining its original and normalized names",
    )

    write_zip("crc_mismatch.zip", [zip_entry("agency.txt", stored, declared_crc_xor=1)])
    LAST_ENTRIES = [{
        "name": "agency.txt",
        "method": zipfile.ZIP_DEFLATED,
        "expected_uncompressed_base64": base64.b64encode(stored).decode("ascii"),
        "expected_error": {"kind": "InvalidEntry", "stage": "finish"},
    }]
    record_case("crc_mismatch.zip", "invalid-entry", "Payload CRC differs from declared CRC", "finish returns a CRC error", expected_error={"kind": "InvalidEntry", "stage": "finish"})

    write_zip(
        "duplicate_broken_copy.zip",
        [zip_entry("stops.txt", b"valid first copy"), zip_entry("stops.txt", b"damaged second copy", declared_crc_xor=1)],
    )
    LAST_ENTRIES = [
        {
            "name": "stops.txt",
            "method": zipfile.ZIP_DEFLATED,
            "expected_uncompressed_base64": base64.b64encode(b"valid first copy").decode("ascii"),
        },
        {
            "name": "stops.txt",
            "method": zipfile.ZIP_DEFLATED,
            "expected_uncompressed_base64": base64.b64encode(b"damaged second copy").decode("ascii"),
            "expected_error": {"kind": "InvalidEntry", "stage": "finish"},
        },
    ]
    record_case(
        "duplicate_broken_copy.zip",
        "valid-with-incomplete-comparison",
        "Duplicate comparison cannot finish because one copy has a CRC mismatch",
        "Comparison is Incomplete { reason: CrcMismatch }; v1 pipeline compatibility maps it to Different/ARC_038 while first-copy validation continues",
    )

    damaged = b"same declared bytes"
    write_zip(
        "duplicate_broken_stream.zip",
        [
            zip_entry("stops.txt", damaged),
            zip_entry("stops.txt", damaged, compressed_override=b"\x07\x00\xff"),
        ],
    )
    LAST_ENTRIES = [
        {
            "name": "stops.txt",
            "method": zipfile.ZIP_DEFLATED,
            "expected_uncompressed_base64": base64.b64encode(damaged).decode("ascii"),
        },
        {
            "name": "stops.txt",
            "method": zipfile.ZIP_DEFLATED,
            "expected_uncompressed_base64": base64.b64encode(damaged).decode("ascii"),
            "expected_error": {"kind": "InvalidEntry", "stage": "read"},
        },
    ]
    record_case(
        "duplicate_broken_stream.zip",
        "valid-with-incomplete-comparison",
        "Duplicate comparison encounters a malformed DEFLATE stream after metadata matches",
        "Size/CRC precheck passes, then the comparison result is Incomplete with an entry-read reason",
    )

    write_zip("broken_deflate.zip", [zip_entry("stops.txt", b"expected bytes", compressed_override=b"\x07\x00\xff")])
    LAST_ENTRIES = [{
        "name": "stops.txt",
        "method": zipfile.ZIP_DEFLATED,
        "expected_uncompressed_base64": base64.b64encode(b"expected bytes").decode("ascii"),
        "expected_error": {"kind": "InvalidEntry", "stage": "read"},
    }]
    record_case("broken_deflate.zip", "invalid-entry", "Invalid raw DEFLATE stream", "Entry read returns a decompression error", expected_error={"kind": "InvalidEntry", "stage": "read"})

    write_zip("unsupported_method_9.zip", [zip_entry("data.bin", b"opaque", method=9)])
    LAST_ENTRIES = [{
        "name": "data.bin",
        "method": 9,
        "expected_uncompressed_base64": base64.b64encode(b"opaque").decode("ascii"),
        "expected_error": {"kind": "Unsupported", "stage": "open"},
    }]
    record_case("unsupported_method_9.zip", "invalid-entry", "Unsupported compression method", "Err includes method code 9", expected_error={"kind": "Unsupported", "stage": "open"})

    write_zip("local_central_flag_mismatch.zip", [zip_entry("agency.txt", stored, local_flags_xor=DESCRIPTOR_FLAG)])
    LAST_ENTRIES = [{
        "name": "agency.txt",
        "method": zipfile.ZIP_DEFLATED,
        "expected_uncompressed_base64": base64.b64encode(stored).decode("ascii"),
    }]
    record_case("local_central_flag_mismatch.zip", "diagnostic", "Local and central general-purpose flags disagree", "Raw local/central mismatch diagnostic; safe reading decision is explicit")

    bad_offset = build_zip([zip_entry("agency.txt", stored, method=zipfile.ZIP_STORED)], central_offset_override=0xFFFFFFFE)
    (HERE / "central_local_offset_out_of_range.zip").write_bytes(bad_offset)
    LAST_ENTRIES = [{"name": "agency.txt", "method": zipfile.ZIP_STORED, "expected_uncompressed_base64": base64.b64encode(stored).decode("ascii")}]
    record_case("central_local_offset_out_of_range.zip", "invalid-archive", "Central-directory local-header offset is out of range", "Err before unbounded read or allocation", expected_error={"kind": "InvalidArchive", "stage": "index"})

    bad_count = build_zip([zip_entry("agency.txt", stored, method=zipfile.ZIP_STORED)], eocd_count_override=2)
    (HERE / "eocd_entry_count_mismatch.zip").write_bytes(bad_count)
    LAST_ENTRIES = [{"name": "agency.txt", "method": zipfile.ZIP_STORED, "expected_uncompressed_base64": base64.b64encode(stored).decode("ascii")}]
    record_case("eocd_entry_count_mismatch.zip", "invalid-archive", "EOCD entry count differs from parsed central-directory count", "Err", expected_error={"kind": "InvalidArchive", "stage": "index"})

    bad_size = build_zip([zip_entry("agency.txt", stored, method=zipfile.ZIP_STORED)], eocd_size_delta=1)
    (HERE / "eocd_central_size_mismatch.zip").write_bytes(bad_size)
    LAST_ENTRIES = [{"name": "agency.txt", "method": zipfile.ZIP_STORED, "expected_uncompressed_base64": base64.b64encode(stored).decode("ascii")}]
    record_case("eocd_central_size_mismatch.zip", "invalid-archive", "EOCD central-directory size differs from bytes consumed", "Err", expected_error={"kind": "InvalidArchive", "stage": "index"})
    write_zip("trailing_central_size_mismatch.zip", [zip_entry("agency.txt", stored, method=zipfile.ZIP_STORED)], eocd_size_delta=1, trailing=b"\r\n")
    record_case("trailing_central_size_mismatch.zip", "invalid-archive", "Bytes after an end record whose central directory does not end at it", "Err: the end record is not accepted", expected_error={"kind": "InvalidArchive", "stage": "index"})

    truncated = build_zip([zip_entry("agency.txt", stored, method=zipfile.ZIP_STORED)])[:-5]
    (HERE / "truncated_archive.zip").write_bytes(truncated)
    LAST_ENTRIES = [{"name": "agency.txt", "method": zipfile.ZIP_STORED, "expected_uncompressed_base64": base64.b64encode(stored).decode("ascii")}]
    record_case("truncated_archive.zip", "invalid-archive", "Archive is cut off before EOCD completes", "Err", expected_error={"kind": "InvalidArchive", "stage": "index"})

    (HERE / "not_zip_html.bin").write_bytes(b"<!DOCTYPE html><title>not a ZIP</title>\n")
    LAST_ENTRIES = []
    record_case("not_zip_html.bin", "invalid-archive", "HTML response saved with a ZIP extension", "ZipUnreadable fatal result; CLI compatibility mapping exits 2", expected_error={"kind": "InvalidArchive", "stage": "index"})
    (HERE / "not_zip_xml.bin").write_bytes(b"<?xml version=\"1.0\"?><Error>not a ZIP</Error>\n")
    LAST_ENTRIES = []
    record_case("not_zip_xml.bin", "invalid-archive", "XML response saved with a ZIP extension", "ZipUnreadable fatal result; CLI compatibility mapping exits 2", expected_error={"kind": "InvalidArchive", "stage": "index"})

    payloads = {"stored_payload_utf8": stored.decode("utf-8"), "local_zip64_payload_utf8": local_data.decode("utf-8")}
    scenarios = [
        {
            "id": "partial-consumption-with-read-ahead",
            "fixture": "deflate_dynamic.zip",
            "operation": "Read a short prefix, retain the unused portion of an allowed read-ahead response in the caller-owned bounded cache, then resume.",
            "expected": "Returned bytes are exactly the expected prefix and suffix; no bytes are duplicated or skipped.",
        },
        {
            "id": "concurrent-independent-entry-readers",
            "fixture": "central_record_split.zip",
            "operation": "Open agency.txt and routes.txt from one source and interleave reads.",
            "expected": "Each reader returns its own manifest bytes and CRC without shared-cursor interference.",
        },
        {
            "id": "diagnostic-sample-and-counter-limits",
            "fixture": "local_central_flag_mismatch.zip",
            "operation": "Repeat a safe-to-continue local/central mismatch event beyond the per-kind sample cap in a synthetic source.",
            "expected": "Only the first 8 examples are retained; the saturating total event count includes every occurrence; storage remains within 256 KiB.",
        },
    ]
    (HERE / "manifest.json").write_text(
        json.dumps(
            {
                "schema_version": 1,
                "generator_versions": {"python": sys.version.split()[0], "zlib_compile": zlib.ZLIB_VERSION, "zlib_runtime": zlib.ZLIB_RUNTIME_VERSION},
                "payloads": payloads,
                "cases": CASES,
                "behavior_scenarios": scenarios,
            },
            ensure_ascii=False,
            indent=2,
        ) + "\n",
        encoding="utf-8",
    )


if __name__ == "__main__":
    generate()
