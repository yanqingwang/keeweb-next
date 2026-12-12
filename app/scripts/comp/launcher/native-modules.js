// The Electron build hosted a separate Node process for Argon2, the keyboard
// emulation used by auto-type, and YubiKey access. The webview shell does not:
// Argon2 runs in WebAssembly, and most desktop-only features are off. Touch ID
// quick unlock is the exception: on macOS the Tauri side stores a random
// Keychain-protected key and uses it to wrap each database's master password.
import * as kdbxweb from 'kdbxweb';
import { invoke, isTauri } from 'util/tauri';

const unsupported = (what) => () => Promise.reject(new Error(`${what} is not supported`));

const toProtected = ({ data, salt }) =>
    new kdbxweb.ProtectedValue(new Uint8Array(data).buffer, new Uint8Array(salt).buffer);

const toError = (err) => {
    if (err instanceof Error) {
        return err;
    }
    if (err && typeof err.message === 'string') {
        return new Error(err.message);
    }
    return new Error(typeof err === 'string' ? err : String(err));
};

const invokeHardware = (command, args) => {
    if (!isTauri) {
        return Promise.reject(new Error('Touch ID is only supported in the desktop app'));
    }
    return invoke(command, args).then(toProtected, (err) => Promise.reject(toError(err)));
};

const invokeHardwareVoid = (command, args) => {
    if (!isTauri) {
        return Promise.reject(new Error('Touch ID is only supported in the desktop app'));
    }
    return invoke(command, args).catch((err) => Promise.reject(toError(err)));
};

const NativeModules = {
    startHost: () => Promise.resolve(),
    hostError: () => {},
    hostDisconnect: () => {},
    hostExit: () => {},
    hostCallback: () => {},
    log: () => {},
    autoRestartHost: () => {},
    call: unsupported('native modules'),
    callNoWait: unsupported('native modules'),

    startUsbListener: () => {},
    stopUsbListener: () => {},
    getYubiKeys: () => Promise.resolve([]),
    yubiKeyChallengeResponse: (yubiKey, challenge, slot, callback) =>
        callback(new Error('YubiKey challenge-response is not supported')),
    yubiKeyCancelChallengeResponse: () => {},

    argon2: unsupported('native Argon2'),
    hardwareCryptoSupported: () =>
        isTauri
            ? invoke('hardware_crypto_status').then(
                  (status) => !!status.available,
                  () => false
              )
            : Promise.resolve(false),
    hardwareCryptoDeleteKey: () =>
        isTauri ? invoke('hardware_crypto_delete_key').catch(() => {}) : Promise.resolve(),
    hardwareAuthenticate: (prompt) => invokeHardwareVoid('hardware_authenticate', { prompt }),
    hardwareEncrypt: (value) =>
        invokeHardware('hardware_encrypt', {
            value: { data: Array.from(value.value), salt: Array.from(value.salt) }
        }),
    hardwareDecrypt: (value, touchIdPrompt) =>
        invokeHardware('hardware_decrypt', {
            value: { data: Array.from(value.value), salt: Array.from(value.salt) },
            touchIdPrompt
        }),

    kbdGetActiveWindow: unsupported('keyboard emulation'),
    kbdGetActivePid: unsupported('keyboard emulation'),
    kbdShowWindow: unsupported('keyboard emulation'),
    kbdText: unsupported('keyboard emulation'),
    kbdTextAsKeys: unsupported('keyboard emulation'),
    kbdKeyPress: unsupported('keyboard emulation'),
    kbdShortcut: unsupported('keyboard emulation'),
    kbdKeyMoveWithModifier: unsupported('keyboard emulation'),
    kbdKeyPressWithCharacter: unsupported('keyboard emulation'),
    kbdEnsureModifierNotPressed: unsupported('keyboard emulation')
};

export { NativeModules };
