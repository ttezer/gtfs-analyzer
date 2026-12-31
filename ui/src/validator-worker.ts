/// <reference lib="webworker" />

import {
  createValidatorSession,
  type ValidatorSession,
} from 'gtfs-sdk';
import {
  currentToday,
  createBlobSdkEngine,
  createSdkEngine,
  initWasm,
  engineMode,
  type EngineMode,
} from './wasm';
import { readBlob } from './read-blob';
import type { FatalError, ValidationResult } from './types';

// ── Request types ─────────────────────────────────────────────────────────────

type ValidateRequest   = { id: number; type: 'validate'; buffer: ArrayBuffer | Blob; configDelta: string; forceSerial?: boolean; forceMemory64?: boolean; forceWasm32?: boolean };
type RerunRequest      = { id: number; type: 'rerun';    configDelta: string };
type ShapeCoordsRequest = { id: number; type: 'shape-coords'; shapeId: string };
type WorkerRequest     = ValidateRequest | RerunRequest | ShapeCoordsRequest;

// ── Response types ─────────────────────────────────────────────────────────────

export type FileListMsg  = { id: number; type: 'file-list'; files: Array<{ name: string; uncompressed_size: number }> };
export type FileDoneMsg  = { id: number; type: 'file-done'; name: string; rows: number; bytes: number };
export type StageDoneMsg = { id: number; type: 'stage';     stage: string; elapsed_ms: number };
export type EngineMsg    = { id: number; type: 'engine';    mode: EngineMode };
export type ResultMsg    = { id: number; type: 'result'; ok: true;  result: ValidationResult }
                         | { id: number; type: 'result'; ok: false; error: FatalError };
export type ShapeCoordsMsg = { id: number; type: 'shape-coords-result'; coords: [number, number][] };

export type WorkerMsg = FileListMsg | FileDoneMsg | StageDoneMsg | EngineMsg | ResultMsg | ShapeCoordsMsg;

// ── State ─────────────────────────────────────────────────────────────────────

let session: ValidatorSession | null = null;
/** The current session reads one specific `Blob`; any other input needs a fresh session. */
let blobSession = false;

// ── Main message listener ───────────────────────────────────────────────────────

self.onmessage = async (event: MessageEvent<WorkerRequest>) => {
  const req = event.data;

  try {
    await initWasm(
      req.type === 'validate' ? (req.forceSerial ?? false) : false,
      req.type === 'validate' ? (req.forceMemory64 ?? false) : false,
      req.type === 'validate' ? (req.forceWasm32 ?? false) : false,
    );

    if (!session || session.engineMode !== engineMode()) {
      session?.dispose();
      session = await createValidatorSession({ today: currentToday(), engine: createSdkEngine() });
      blobSession = false;
    }

    // Map icon: fetch shape geometry on demand for large feeds (cache is live).
    if (req.type === 'shape-coords') {
      const coords = session.getShapeCoords(req.shapeId);
      send<ShapeCoordsMsg>({ id: req.id, type: 'shape-coords-result', coords });
      return;
    }

    if (req.type === 'validate') {
      send<EngineMsg>({ id: req.id, type: 'engine', mode: session.engineMode });
      const blob = req.buffer instanceof Blob ? req.buffer : null;
      if (blob && blob.size >= 2 ** 31 && session.engineMode !== 'wasm64-serial') {
        // Only the Memory64 engine accepts 2 GiB or more; reject before reading the file.
        throw { code: 'ResourceLimit', message: 'Input ZIP exceeds the limit of this browser engine.' } satisfies FatalError;
      }
      // The Memory64 engine reads byte ranges straight from a dropped file (see
      // createBlobSdkEngine), so neither JS nor WASM holds the whole archive. Other engines,
      // and a downloaded ArrayBuffer, take the in-memory path.
      const fromBlob = blob !== null && session.engineMode === 'wasm64-serial';
      if (fromBlob || blobSession) {
        session.dispose();
        session = await createValidatorSession({
          today: currentToday(),
          engine: fromBlob ? createBlobSdkEngine(blob) : createSdkEngine(),
        });
        blobSession = fromBlob;
      }
      const bytes = fromBlob ? new Uint8Array(0) : blob ? await readBlob(blob) : new Uint8Array(req.buffer as ArrayBuffer);
      const tStart = performance.now();
      const stageHandler = (stage: string, elapsed_ms: number) => {
        send<StageDoneMsg>({ id: req.id, type: 'stage', stage, elapsed_ms });
        console.log(`[time] ${stage}: +${elapsed_ms}ms — ${((performance.now() - tStart) / 1000).toFixed(1)}s toplam`);
      };
      const run = await session.validate(bytes, {
        config: parseConfigDelta(req.configDelta),
        callbacks: {
          onFileList: (files) => send<FileListMsg>({ id: req.id, type: 'file-list', files }),
          onFileDone: (file) => send<FileDoneMsg>({ id: req.id, type: 'file-done', name: file.name, rows: file.rows, bytes: file.bytes }),
          onStageDone: stageHandler,
        },
      });
      respondWithValidationResult(req.id, run.result);
      return;
    }

    // Rerun (config change)
    const tStart = performance.now();
    const stageHandler = (stage: string, elapsed_ms: number) => {
      send<StageDoneMsg>({ id: req.id, type: 'stage', stage, elapsed_ms });
      console.log(`[time] ${stage}: +${elapsed_ms}ms — ${((performance.now() - tStart) / 1000).toFixed(1)}s toplam`);
    };
    const run = await session.rerun({
      config: parseConfigDelta(req.configDelta),
      callbacks: { onStageDone: stageHandler },
    });
    respondWithValidationResult(req.id, run.result);

  } catch (error: unknown) {
    // Custom fields on Error subclasses may be lost by the Worker's structured clone;
    // always send a plain FatalError object to the UI.
    if (error !== null && typeof error === 'object' && 'code' in error) {
      const candidate = error as { code: FatalError['code']; message?: unknown; detail?: string };
      send<ResultMsg>({
        id: req.id,
        type: 'result',
        ok: false,
        error: {
          code: candidate.code,
          // The SDK's message is a general sentence; the engine's own text is in `detail`.
          message: candidate.detail ?? (error instanceof Error ? error.message : String(candidate.message ?? error)),
        },
      });
      return;
    }
    const message = error instanceof Error ? error.message : String(error);
    send<ResultMsg>({ id: req.id, type: 'result', ok: false, error: { code: 'ZipUnreadable', message } });
  }
};

// ── Helpers ───────────────────────────────────────────────────────────────

function send<T extends WorkerMsg>(msg: T): void {
  postMessage(msg);
}

function respondWithValidationResult(id: number, result: ValidationResult): void {
  send<ResultMsg>({ id, type: 'result', ok: true, result });
}

function parseConfigDelta(configDelta: string): Record<string, unknown> | undefined {
  if (!configDelta || configDelta === '{}') return undefined;
  try {
    const parsed: unknown = JSON.parse(configDelta);
    if (parsed === null || typeof parsed !== 'object' || Array.isArray(parsed)) throw new Error("Config must be an object.");
    return parsed as Record<string, unknown>;
  } catch (error: unknown) {
    const detail = error instanceof Error ? error.message : String(error);
    throw {
      code: 'InvalidInput',
      message: detail,
      params: { variant: 'config_parse', detail },
    } satisfies FatalError;
  }
}

export {};
