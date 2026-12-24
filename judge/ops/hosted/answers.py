"""Has the official compiler compile the table of scalar operators, and writes what its programs compute.

usage: answers.py compute ROWS SHARD SHARDS RECORDS
       answers.py merge ROWS ANSWERS RECORDS...

ROWS is the program `judge/ops/rows`, which the official compiler has compiled too. The first command does one of SHARDS equal
parts of the work, and writes its records to the file RECORDS. It fails, and names the rows, if the official interpreter gives
another record. The second puts such files together. ANSWERS starts with the fingerprint of the table and the first 8 bytes of
the SHA-256 of the official compiler, and then has all records in the order of their numbers. Each has two numbers of 8 bytes.
"""

import json
import multiprocessing
import os
import pathlib
import struct
import subprocess
import sys
import tempfile
import time

PINS = pathlib.Path(__file__).resolve().parents[3] / "pins/pins.json"

PARTS = "Edges,Whole,First,Rest,Cross,Sweep"

# A program goes through this many rows, or through every `f32` for one row.
ROWS_AT_ONCE = 20

SECONDS = 3600


def pairs(data):
    """Reads records."""
    return list(struct.iter_unpack("<QQ", data))


def compute(task):
    """Gives the records of these parts of these rows, those that the interpreter gives otherwise, and the seconds that it took."""
    rows, parts, numbers = task
    start = time.monotonic()
    with tempfile.TemporaryDirectory() as folder:
        name = pathlib.Path(folder, "table")
        subprocess.run([rows, "make", name, parts, ",".join(map(str, numbers))], check=True)
        program = name.with_suffix(".program")
        program.chmod(0o755)
        run = subprocess.run([program], stdin=subprocess.DEVNULL, stdout=subprocess.PIPE, timeout=SECONDS, check=True)
        records = pairs(run.stdout)
        found = dict(records)
        different = [number for number, value in pairs(name.with_suffix(".expected").read_bytes()) if found.get(number) != value]
    return records, different, parts, time.monotonic() - start


def compute_all(rows, shard, shards, out):
    """Computes the records of a shard."""
    names = subprocess.run([rows, "list"], check=True, stdout=subprocess.PIPE, text=True).stdout.splitlines()
    numbers, count = range(len(names)), -(-len(names) // ROWS_AT_ONCE)
    # The first take far longer than the others. A row that has no such part gives no records.
    tasks = [(rows, "All", [row]) for row in numbers if names[row].split()[1] in ("f32", "maybe_f32")]
    tasks += [(rows, PARTS, numbers[first::count]) for first in range(count)]
    tasks = tasks[int(shard) :: int(shards)]
    records, different, seconds = [], [], {}
    with multiprocessing.Pool(os.cpu_count()) as pool:
        for some, wrong, parts, took in pool.imap_unordered(compute, tasks):
            records += some
            different += wrong
            seconds[parts] = seconds.get(parts, 0) + took
    pathlib.Path(out).write_bytes(b"".join(struct.pack("<QQ", *it) for it in records))
    print(f"{len(tasks)} programs and {len(records)} records, in seconds of a processor: {seconds}")
    for number in sorted(different):
        print(f"the interpreter gives another record {number:#x}: {names[number >> 32]}")
    if different:
        sys.exit(1)


def merge(rows, out, *files):
    """Puts the records of all shards together."""
    fingerprint = subprocess.run([rows, "fingerprint"], check=True, stdout=subprocess.PIPE, text=True).stdout
    records = sorted(it for file in files for it in pairs(pathlib.Path(file).read_bytes()))
    if len({number for number, _ in records}) != len(records):
        sys.exit("two records have the same number")
    compiler = bytes.fromhex(json.loads(PINS.read_text())["compiler"]["sha256"])[:8]
    data = struct.pack("<Q", int(fingerprint, 16)) + compiler + b"".join(struct.pack("<QQ", *it) for it in records)
    pathlib.Path(out).write_bytes(data)
    print(f"{len(records)} records of {len(files)} shards")


if __name__ == "__main__":
    {"compute": compute_all, "merge": merge}[sys.argv[1]](*sys.argv[2:])
