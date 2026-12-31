import { expect } from 'chai';
import * as kdbxweb from 'kdbxweb';
import { box as naclBox } from 'tweetnacl';
import { ProtocolImpl } from 'comp/extension/protocol-impl';
import { RuntimeDataModel } from 'models/runtime-data-model';

describe('Browser extension protocol', () => {
    it('returns a non-zero error code for an ordinary handler error', () => {
        const response = ProtocolImpl.errorToResponse(
            new Error('permission dialog is already open'),
            { action: 'set-login' }
        );

        expect(response.action).to.equal('set-login');
        expect(response.error).to.equal('permission dialog is already open');
        expect(response.errorCode).to.be.greaterThan(0);
    });

    it('preserves an explicit protocol error code', () => {
        const error = new Error('user rejected');
        error.code = '6';

        expect(ProtocolImpl.errorToResponse(error, { action: 'set-login' }).errorCode).to.equal(6);
    });

    it('creates separate browser saves and persists them with restored auto consent', async () => {
        const clientId = 'protocol-test-client';
        const extensionKeys = naclBox.keyPair();

        const group = { id: 'browser-group', file: null };
        const file = {
            id: 'database-file',
            active: true,
            getGroup(id) {
                return id === group.id ? group : undefined;
            }
        };
        group.file = file;

        const createdEntries = [];
        const saveCalls = [];
        const appModel = {
            files: Object.assign([file], { hasOpenFiles: () => true }),
            createNewEntryWithFields(targetGroup, fields) {
                const entry = { file: targetGroup.file, fields };
                createdEntries.push(entry);
                return entry;
            },
            saveFileAfterMutation(targetFile, callback) {
                saveCalls.push(targetFile);
                callback();
            }
        };

        ProtocolImpl.init({
            appModel,
            logger: { debug() {}, info() {}, error() {} },
            sendEvent() {}
        });

        const keyExchangeNonce = kdbxweb.ByteUtils.bytesToBase64(new Uint8Array(24));
        const keyExchange = await ProtocolImpl.handleRequest(
            {
                action: 'change-public-keys',
                clientID: clientId,
                publicKey: kdbxweb.ByteUtils.bytesToBase64(extensionKeys.publicKey),
                nonce: keyExchangeNonce
            },
            { connectionId: 1, extensionName: 'KeePassXC-Browser' }
        );
        const appPublicKey = kdbxweb.ByteUtils.base64ToBytes(keyExchange.publicKey);

        ProtocolImpl.setClientPermissions(clientId, {
            allFiles: true,
            files: [],
            askGet: 'multiple'
        });
        RuntimeDataModel.extensionSaveConfig = {
            askSave: 'auto',
            fileId: file.id,
            groupId: group.id
        };

        let requestNumber = 0;
        const saveLogin = async (login) => {
            const nonce = new Uint8Array(24);
            nonce[23] = ++requestNumber;
            const payload = {
                action: 'set-login',
                url: 'https://example.test/login',
                login,
                password: `${login}-value`
            };
            const message = naclBox(
                new TextEncoder().encode(JSON.stringify(payload)),
                nonce,
                appPublicKey,
                extensionKeys.secretKey
            );
            const response = await ProtocolImpl.handleRequest(
                {
                    action: 'set-login',
                    clientID: clientId,
                    nonce: kdbxweb.ByteUtils.bytesToBase64(nonce),
                    message: kdbxweb.ByteUtils.bytesToBase64(message)
                },
                { connectionId: 1, extensionName: 'KeePassXC-Browser' }
            );

            if (response.errorCode) {
                throw new Error(response.error);
            }
            const opened = naclBox.open(
                kdbxweb.ByteUtils.base64ToBytes(response.message),
                kdbxweb.ByteUtils.base64ToBytes(response.nonce),
                appPublicKey,
                extensionKeys.secretKey
            );
            expect(opened).to.not.equal(null);
            return JSON.parse(new TextDecoder().decode(opened));
        };

        try {
            const first = await saveLogin('alice');
            const second = await saveLogin('bob');

            expect(first.success).to.equal('true');
            expect(second.success).to.equal('true');
            expect(first.error).to.equal('');
            expect(second.error).to.equal('');
            expect(createdEntries).to.have.length(2);
            expect(saveCalls).to.have.length(2);
            expect(createdEntries[0].fields.UserName).to.equal('alice');
            expect(createdEntries[1].fields.UserName).to.equal('bob');
            expect(saveCalls[0]).to.equal(file);
            expect(saveCalls[1]).to.equal(file);
        } finally {
            ProtocolImpl.cleanup();
            delete RuntimeDataModel.extensionSaveConfig;
        }
    });
});
