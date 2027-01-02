#!/usr/bin/env -S node --liftoff --liftoff-only --no-wasm-jitless --no-wasm-lazy-compilation
"use strict";

const fs = require("node:fs");
const interactive = process.argv[1] === "xeno-pipe";
const pipe = interactive || process.argv[1] === "xeno-buffer";
if (!pipe && process.argv.length !== 3) {
    console.error("usage: node scripts/wasm.cjs <file.wasm>");
    process.exit(1);
}

const frame = Buffer.alloc(6);
const byte = Buffer.alloc(1);
let api, compiled;

function readExact(size) {
    const data = Buffer.allocUnsafe(size);
    let offset = 0;
    while (offset < size) {
        const n = fs.readSync(0, data, offset, size - offset);
        if (n === 0) throw new Error("unexpected EOF in JIT pipe");
        offset += n;
    }
    return data;
}

function send(code, offset) {
    frame.writeUInt16LE(code);
    frame.writeUInt32LE(offset, 2);
    fs.writeSync(1, frame);
}

function position() {
    return Number((api?.["xeno.fault"]?.value ?? 0n) >> 8n);
}

function read() {
    if (!interactive) return fs.readSync(0, byte) === 0 ? -1 : byte[0];
    send(256, position());
    return readExact(2).readInt16LE();
}

function write(value, offset) {
    if (pipe) send(value, offset ?? position());
    else {
        byte[0] = value;
        fs.writeSync(1, byte);
    }
}

function writeErr(value) {
    byte[0] = value;
    while (true) {
        try {
            return fs.writeSync(2, byte) === 1 ? 1 : 0;
        } catch (error) {
            if (error.code !== "EINTR") return 0;
        }
    }
}

try {
    const bytes = pipe ? readExact(readExact(4).readUInt32LE()) : fs.readFileSync(process.argv[2]);
    compiled = new WebAssembly.Module(bytes);
    api = new WebAssembly.Instance(compiled, {xeno: {read, write, write_err: writeErr}}).exports;
    if (typeof api.main !== "function") throw new Error("missing main function");
    const result = api.main();
    if (result !== undefined) {
        // A successful return clears the fault position before the host prints main's result.
        const entry = pipe ? Number(process.argv[2]) : 0;
        for (const value of Buffer.from(result + "\n")) write(value, entry);
    }
    if (pipe) send(258, 0);
} catch (error) {
    const fault = api?.["xeno.fault"]?.value ?? 0n;
    let message = error.message;
    if (fault & 255n) {
        const [errors] = WebAssembly.Module.customSections(compiled, "xeno.errors");
        message = Buffer.from(errors).toString().split("\0")[Number(fault & 255n) - 1];
    }
    if (pipe) {
        send(fault & 255n ? 257 : 259, position());
        fs.writeSync(1, message);
    } else if (fault & 255n) {
        console.error(`error at source byte ${position()}: ${message}`);
    } else {
        console.error(`Wasm engine: ${message}`);
    }
    process.exitCode = 1;
}
