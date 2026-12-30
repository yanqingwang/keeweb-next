import { expect } from 'chai';
import { ProtocolImpl } from 'comp/extension/protocol-impl';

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
});
