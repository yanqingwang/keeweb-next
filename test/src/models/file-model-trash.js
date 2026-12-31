import { expect } from 'chai';
import * as kdbxweb from 'kdbxweb';
import { FileModel } from 'models/file-model';

function credentials() {
    return new kdbxweb.KdbxCredentials(kdbxweb.ProtectedValue.fromString('test'));
}

function setTitle(entry, title) {
    entry.fields.set('Title', title);
}

describe('FileModel trash traversal', () => {
    it('hides recycle-bin entries from the default listing but shows them in trash', () => {
        const db = kdbxweb.Kdbx.create(credentials(), 'Trash test');
        const root = db.getDefaultGroup();
        const normalGroup = db.createGroup(root, 'Normal');

        const activeEntry = db.createEntry(normalGroup);
        setTitle(activeEntry, 'Active entry');

        const deletedEntry = db.createEntry(root);
        setTitle(deletedEntry, 'Aliyun-wordpress');
        db.remove(deletedEntry);

        const file = new FileModel({ id: 'trash-test-file' });
        file.db = db;
        file.readModel();

        const visibleTitles = [];
        file.forEachEntry({}, (entry) => visibleTitles.push(entry.title));
        expect(visibleTitles).to.eql(['Active entry']);

        const trashTitles = [];
        file.forEachEntry({ trash: true }, (entry) => trashTitles.push(entry.title));
        expect(trashTitles).to.eql(['Aliyun-wordpress']);
    });

    it('excludes recycle-bin entries from search even when the bin allows searching', () => {
        const db = kdbxweb.Kdbx.create(credentials(), 'Trash search test');
        const root = db.getDefaultGroup();
        const normalGroup = db.createGroup(root, 'Normal');

        const activeEntry = db.createEntry(normalGroup);
        setTitle(activeEntry, 'Aliyun-wordpress active');

        const deletedEntry = db.createEntry(root);
        setTitle(deletedEntry, 'Aliyun-wordpress');
        db.remove(deletedEntry);

        const trashGroup = db.getGroup(db.meta.recycleBinUuid);
        trashGroup.enableSearching = true;
        const nestedTrashGroup = db.createGroup(trashGroup, 'Old');
        const nestedDeletedEntry = db.createEntry(nestedTrashGroup);
        setTitle(nestedDeletedEntry, 'Aliyun-wordpress nested');

        const file = new FileModel({ id: 'trash-search-test-file' });
        file.db = db;
        file.readModel();

        const visibleTitles = [];
        file.forEachEntry({ textLower: 'aliyun-wordpress' }, (entry) =>
            visibleTitles.push(entry.title)
        );
        expect(visibleTitles).to.eql(['Aliyun-wordpress active']);

        const trashTitles = [];
        file.forEachEntry({ trash: true, textLower: 'aliyun-wordpress' }, (entry) =>
            trashTitles.push(entry.title)
        );
        expect(trashTitles).to.eql(['Aliyun-wordpress', 'Aliyun-wordpress nested']);

        const allTitles = [];
        file.forEachEntry({ includeDisabled: true, textLower: 'aliyun-wordpress' }, (entry) =>
            allTitles.push(entry.title)
        );
        expect(allTitles.sort()).to.eql(
            ['Aliyun-wordpress active', 'Aliyun-wordpress', 'Aliyun-wordpress nested'].sort()
        );
    });
});
