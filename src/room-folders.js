(function () {
    'use strict';
    const managed = new Map();
    let folderContainer = null;
    const folderWrappers = new Set();
    const rootLists = new Map();
    const rootHeadings = new Map();
    const sharedScrollHosts = new Set(), sharedFlow = new Set(), sharedDividers = new Set(), sharedBranchOrder = new Map();
    function folderAttr(element, name, value) {
        const next = String(value); if (element.getAttribute(name) !== next) element.setAttribute(name, next);
    }
    function folderOrder(element, value) {
        const next = String(value); if (element.style.order !== next) element.style.order = next;
    }
    function folderStyle(element, name, value) {
        const next = String(value);
        if ((element.style.getPropertyValue?.(name) ?? element.style[name]) !== next) element.style.setProperty(name, next);
    }
    function folderClass(element, name) { if (!element.classList.contains(name)) element.classList.add(name); }
    let scrollHost = null, scrollingUntil = 0, scheduledFrame = false, scheduledTimer = null;
    const isScrolling = () => Date.now() < scrollingUntil;
    function noteSidebarScroll() { scrollingUntil = Date.now() + 180; }
    function trackScrollHost(host) {
        if (host === scrollHost) return;
        scrollHost?.removeEventListener?.('scroll', noteSidebarScroll, true);
        scrollHost?.removeEventListener?.('wheel', noteSidebarScroll);
        scrollHost?.removeEventListener?.('touchmove', noteSidebarScroll);
        scrollHost = host; scrollingUntil = 0;
        host?.addEventListener('scroll', noteSidebarScroll, {capture:true, passive:true});
        host?.addEventListener('wheel', noteSidebarScroll, {passive:true});
        host?.addEventListener('touchmove', noteSidebarScroll, {passive:true});
    }
    function scheduleMount() {
        if (scheduledFrame || scheduledTimer !== null) return;
        if (isScrolling()) {
            scheduledTimer = setTimeout(() => { scheduledTimer = null; scheduleMount(); }, Math.max(1, scrollingUntil - Date.now()));
            return;
        }
        scheduledFrame = true;
        const run = () => { scheduledFrame = false; if (isScrolling()) scheduleMount(); else mount(); };
        if (typeof window.requestAnimationFrame === 'function') window.requestAnimationFrame(run);
        else if (typeof setTimeout === 'function') setTimeout(run, 16);
        else run();
    }
    function isMergeEnabled() {
        try { return JSON.parse(localStorage.getItem('thk-toolkit.nativeFolderMerge.' + (accountId() || 'default')) || 'true') !== false; }
        catch (_) { return true; }
    }
    function setMergeEnabled(enabled) {
        if (!accountId()) throw new Error(text('unavailable'));
        localStorage.setItem('thk-toolkit.nativeFolderMerge.' + accountId(), JSON.stringify(!!enabled));
        mount(); return !!enabled;
    }
    const labels = {
        vi: {child:'+ Thư mục con', parent:'Thư mục cha', root:'[Thư mục gốc]', name:'Tên thư mục', rooms:'Chọn phòng', search:'Tìm phòng…', save:'Lưu', local:'Quan hệ thư mục cha/con được lưu trên thiết bị này.', failed:'Không lưu được thay đổi. Vui lòng thử lại.', unavailable:'Chưa đọc được chức năng danh mục của Chatwork.', stale:'Thư mục đã thay đổi. Hãy mở lại và chọn thư mục cha.'},
        en: {child:'+ Subfolder', parent:'Parent folder', root:'[Root folder]', name:'Folder name', rooms:'Select rooms', search:'Find rooms…', save:'Save', local:'Folder nesting is saved on this device.', failed:'Could not save changes. Please try again.', unavailable:'Chatwork category services are not available.', stale:'Folders have changed. Reopen and choose a parent.'},
        ja: {child:'+ 子フォルダ', parent:'親フォルダ', root:'[ルートフォルダ]', name:'フォルダ名', rooms:'ルームを選択', search:'ルームを検索…', save:'保存', local:'フォルダ階層はこの端末に保存されます。', failed:'保存できませんでした。もう一度お試しください。', unavailable:'Chatworkのカテゴリを読み込めません。', stale:'フォルダが変更されました。親フォルダを選択し直してください。'}
    };
    const text = key => (labels[window.__thkToolkit?.getLanguage() || 'en'] || labels.en)[key];
    Object.assign(labels.vi, {all:'Tất cả',group:'Nhóm',direct:'Người dùng',mychat:'Chat của tôi',reload:'Tải lại',selectAll:'Chọn các mục đang lọc',clear:'Bỏ chọn',loading:'Đang cập nhật danh sách…',empty:'Không có mục phù hợp.',pending:'Chưa có phòng chat — mở cuộc trò chuyện trước khi thêm vào danh mục.',cached:'Chưa tải lại được; đang hiển thị dữ liệu hiện có.',selected:'đã chọn',items:'mục'});
    Object.assign(labels.en, {all:'All',group:'Groups',direct:'People',mychat:'My Chat',reload:'Refresh',selectAll:'Select filtered items',clear:'Clear selection',loading:'Refreshing directory…',empty:'No matching items.',pending:'No chat yet — open a conversation before adding it to a category.',cached:'Refresh failed; showing available data.',selected:'selected',items:'items'});
    Object.assign(labels.ja, {all:'すべて',group:'グループ',direct:'ユーザー',mychat:'マイチャット',reload:'再読み込み',selectAll:'絞り込みを選択',clear:'選択解除',loading:'一覧を更新中…',empty:'該当する項目はありません。',pending:'チャットを開始してからカテゴリに追加してください。',cached:'再読み込みできません。保存済みの一覧を表示しています。',selected:'選択',items:'件'});
    Object.assign(labels.vi, {transferInvalid:'File cây thư mục không hợp lệ hoặc không được hỗ trợ.', transferAccount:'File này thuộc tài khoản Chatwork khác.', transferCycle:'Cây thư mục bị lặp hoặc có quá nhiều cấp.', reorder:'Sắp xếp lại danh mục', reorderHint:'Điều chỉnh vị trí và thứ tự các thư mục theo cây phân cấp hiện tại.', pos:'Vị trí', up:'▲ Lên', down:'▼ Xuống', saveOrder:'Lưu thứ tự', resetOrder:'Mặc định', roomsCount:'phòng', rootBadge:'Thư mục gốc', subfolderBadge:'Thư mục con'});
    Object.assign(labels.en, {transferInvalid:'Invalid or unsupported folder tree file.', transferAccount:'This file belongs to another Chatwork account.', transferCycle:'The folder tree contains a cycle or too many levels.', reorder:'Reorder categories', reorderHint:'Adjust folder positions and order matching the current hierarchy.', pos:'Position', up:'▲ Up', down:'▼ Down', saveOrder:'Save order', resetOrder:'Reset', roomsCount:'rooms', rootBadge:'Root folder', subfolderBadge:'Subfolder'});
    Object.assign(labels.ja, {transferInvalid:'フォルダツリーファイルが無効か未対応です。', transferAccount:'別のChatworkアカウントのファイルです。', transferCycle:'フォルダに循環参照があるか、階層が深すぎます。', reorder:'カテゴリーの並び替え', reorderHint:'現在のツリー構造に合わせてフォルダの表示順を調整します。', pos:'位置', up:'▲ 上へ', down:'▼ 下へ', saveOrder:'順序を保存', resetOrder:'初期順', roomsCount:'ルーム', rootBadge:'ルートフォルダ', subfolderBadge:'子フォルダ'});
    const value = object => object?.getValue?.() ?? object?.value ?? object;
    function services() {
        const app = window.CW?.application;
        return {categories:app?.domainServiceContext?.customCategoryService, api:app?.applicationAPIServiceContext?.categoryAPIService, filters:app?.applicationServiceContext?.roomListFilterService};
    }
    function categories() {
        try {
            // Read the repository directly: getSortedCategories() alphabetizes names.
            const service = services().categories;
            const repository = service?.customCategoryRepository ?? service?.categoryRepository;
            const records = repository?.getAll?.() ?? Object.values(repository?.entities || {});
            return records.map(category => ({
                id:String(value(category.identity)), name:String(category.getName?.() ?? value(category.name) ?? ''),
                rooms:(category.getRoomIds?.() || category.roomIds || []).map(id => String(value(id)))
            }));
        } catch (_) { return []; }
    }
    function storageKey() {
        return 'thk-toolkit.nativeFolderParents.' + (accountId() || 'default');
    }
    function accountId() {
        let account = window.CW?.application?.myId;
        for (let depth = 0; account && typeof account === 'object' && depth < 5; depth++) {
            account = account.getValue?.() ?? account.value ?? account.userId ?? account.identity;
        }
        return typeof account === 'string' || typeof account === 'number' ? String(account) : '';
    }
    function exportTree() {
        const account = accountId();
        if (!account || !services().categories) throw new Error(text('unavailable'));
        const list = categories(), tree = new Map(flatten(buildTree(list, readParents(), readFolderOrder())).map(folder => [folder.id, folder]));
        return {format:'thk-chat.folder-tree', version:1, accountId:account, exportedAt:new Date().toISOString(),
            folders:list.map(folder => ({id:folder.id, name:folder.name, parentId:tree.get(folder.id).parentId})),
            order:readFolderOrder()};
    }
    function previewImport(data) {
        const invalid = () => { throw new Error(text('transferInvalid')); };
        if (!data || data.format !== 'thk-chat.folder-tree' || data.version !== 1 || typeof data.accountId !== 'string'
            || !Array.isArray(data.folders) || data.folders.length > 5000) invalid();
        if (!accountId() || !services().categories) throw new Error(text('unavailable'));
        if (data.accountId !== accountId()) throw new Error(text('transferAccount'));
        const imported = new Map();
        const validId = id => typeof id === 'string' && id.length > 0 && id.length <= 128 && !['__proto__','constructor','prototype'].includes(id);
        for (const folder of data.folders) {
            if (!folder || !validId(folder.id) || typeof folder.parentId !== 'string'
                || folder.parentId !== '' && !validId(folder.parentId) || imported.has(folder.id)) invalid();
            imported.set(folder.id, folder.parentId);
        }
        for (const parent of imported.values()) if (parent && !imported.has(parent)) invalid();
        const validate = graph => {
            for (const id of graph.keys()) {
                const seen = new Set(); let next = id;
                while (next && graph.has(next)) {
                    if (seen.has(next) || seen.size >= 100) throw new Error(text('transferCycle'));
                    seen.add(next); next = graph.get(next);
                }
            }
        };
        validate(imported);
        const list = categories(), existing = new Set(list.map(folder => folder.id));
        const current = readParents(), parents = {...current};
        let count = 0, skipped = 0, changes = 0;
        for (const [id, parent] of imported) {
            // Devices can have a newer category list than the exported snapshot.
            if (!existing.has(id) || parent && !existing.has(parent)) { skipped++; continue; }
            if ((current[id] || '') !== parent) changes++;
            if (parent) parents[id] = parent; else delete parents[id];
            count++;
        }
        // A valid file can still create a cycle through a device-only branch.
        validate(new Map(list.map(folder => [folder.id, String(parents[folder.id] || '')])));
        return {parents, count, skipped, changes};
    }
    function importTree(data) {
        const result = previewImport(data);
        // One local write after all validation: server category memberships stay intact.
        writeParents(result.parents);
        if (data && data.order && typeof data.order === 'object' && !Array.isArray(data.order)) {
            writeFolderOrder(data.order);
        }
        mount();
        return {count:result.count, skipped:result.skipped, changes:result.changes};
    }
    function orderStorageKey() {
        return 'thk-toolkit.nativeFolderOrder.' + (accountId() || 'default');
    }
    function readFolderOrder() {
        try { const result = JSON.parse(localStorage.getItem(orderStorageKey()) || '{}'); return result && typeof result === 'object' && !Array.isArray(result) ? result : {}; }
        catch (_) { return {}; }
    }
    function writeFolderOrder(order) {
        if (!order || typeof order !== 'object' || Object.keys(order).length === 0) {
            if (typeof localStorage.removeItem === 'function') localStorage.removeItem(orderStorageKey());
            else localStorage.setItem(orderStorageKey(), '{}');
        } else {
            localStorage.setItem(orderStorageKey(), JSON.stringify(order));
        }
    }
    function readParents() {
        try { const result = JSON.parse(localStorage.getItem(storageKey()) || '{}'); return result && typeof result === 'object' && !Array.isArray(result) ? result : {}; }
        catch (_) { return {}; }
    }
    function writeParents(parents) { localStorage.setItem(storageKey(), JSON.stringify(parents)); }
    function sortSiblings(nodes, preferredIds) {
        if (!Array.isArray(preferredIds) || preferredIds.length === 0) return nodes;
        const rankMap = new Map();
        preferredIds.forEach((id, idx) => rankMap.set(String(id), idx));
        return [...nodes].sort((a, b) => {
            const rankA = rankMap.has(a.id) ? rankMap.get(a.id) : 100000;
            const rankB = rankMap.has(b.id) ? rankMap.get(b.id) : 100000;
            if (rankA !== rankB) return rankA - rankB;
            return 0;
        });
    }
    function buildTree(list, parents, orderMap = readFolderOrder()) {
        const nodes = new Map(list.map(category => [category.id, {...category, parentId:'', children:[]}]));
        for (const node of nodes.values()) {
            const parent = String(parents[node.id] || '');
            const seen = new Set([node.id]); let next = parent; let valid = true;
            while (next && nodes.has(next)) {
                if (seen.has(next)) { valid = false; break; }
                seen.add(next); next = String(parents[next] || '');
            }
            if (valid && nodes.has(parent)) node.parentId = parent;
        }
        let roots = [];
        for (const node of nodes.values()) {
            if (node.parentId) nodes.get(node.parentId).children.push(node); else roots.push(node);
        }
        if (orderMap && typeof orderMap === 'object') {
            roots = sortSiblings(roots, orderMap['']);
            for (const node of nodes.values()) {
                if (node.children.length > 1) {
                    node.children = sortSiblings(node.children, orderMap[node.id]);
                }
            }
        }
        return roots;
    }
    function getTree() { return buildTree(categories(), readParents(), readFolderOrder()); }
    function flatten(tree, depth = 0, prefix = '') {
        return tree.flatMap(node => [{...node, depth, path:prefix + node.name}, ...flatten(node.children, depth + 1, prefix + node.name + ' / ')]);
    }
    function validParent(list, id, parent) {
        if (!parent) return true;
        const map = new Map(flatten(buildTree(list, readParents())).map(node => [node.id, node]));
        const seen = new Set([id]); let next = parent;
        while (next) {
            if (!map.has(next) || seen.has(next)) return false;
            seen.add(next); next = map.get(next).parentId;
        }
        return true;
    }
    function reparent(id, parent) {
        const list = categories();
        if (!list.some(category => category.id === id) || !validParent(list, id, parent)) throw new Error(text('stale'));
        const parents = readParents();
        if (parent) parents[id] = parent; else delete parents[id];
        writeParents(parents);
    }
    async function saveCategory(name, rooms, existingId = '') {
        const application = window.CW?.application, owner = storageKey();
        const {api, filters} = services();
        if (!api?.add || !api?.update || !filters?.refreshCategory) throw new Error(text('unavailable'));
        // Refresh with the complete current category map: the native refresh method
        // overwrites its repository, so a partial map would remove other categories.
        let id = existingId, record;
        if (id) record = await api.update(id, name, rooms);
        else { id = String(await api.add(name, rooms)); record = {name, list:rooms}; }
        if (window.CW?.application !== application || storageKey() !== owner) throw new Error(text('stale'));
        if (!id || id === 'undefined' || !record || !Array.isArray(record.list)) throw new Error(text('failed'));
        const all = Object.fromEntries(categories().map(category => [category.id, {name:category.name, list:category.rooms}]));
        all[id] = record;
        filters.refreshCategory(all);
        return id;
    }
    function node(tag, className, content) {
        const element = document.createElement(tag);
        if (className) element.className = className;
        if (content !== undefined) element.textContent = content;
        return element;
    }
    function reveal(parent) {
        const map = new Map(flatten(getTree()).map(folder => [folder.id, folder]));
        const seen = new Set();
        while (parent && !seen.has(parent)) {
            seen.add(parent);
            for (const [header, state] of managed) {
                if (state.id === parent && header.getAttribute('aria-expanded') === 'false') header.click();
            }
            parent = map.get(parent)?.parentId;
        }
    }
    function openEditor(id, createChild = false) {
        const list = flatten(getTree());
        const folder = list.find(folder => folder.id === id);
        if (!folder) return;
        const view = window.__thkToolkit?.panel(text(createChild ? 'child' : 'parent') + ': ' + folder.name);
        if (!view) return;
        const owner = storageKey();
        let createdId = '';
        const name = createChild ? node('input', 'thk-input-field') : null;
        if (name) { const label = node('label', 'thk-toolkit-label', text('name')); label.appendChild(name); view.body.appendChild(label); }
        const parentLabel = node('label', 'thk-toolkit-label', text('parent'));
        const parentSelect = node('select', 'thk-input-field');
        const rootOption = node('option', '', text('root')); rootOption.value = ''; parentSelect.appendChild(rootOption);
        list.filter(candidate => createChild || validParent(categories(), id, candidate.id)).forEach(candidate => {
            const option = node('option', '', candidate.path); option.value = candidate.id; parentSelect.appendChild(option);
        });
        parentSelect.value = createChild ? id : folder.parentId;
        parentLabel.appendChild(parentSelect); view.body.appendChild(parentLabel);
        const posLabel = node('label', 'thk-toolkit-label', text('pos'));
        const posInput = node('input', 'thk-input-field');
        posInput.type = 'number'; posInput.min = '1';
        function updatePosRange() {
            const currentP = parentSelect.value;
            const currentTree = buildTree(categories(), readParents(), readFolderOrder());
            let siblings = [];
            if (!currentP) {
                siblings = currentTree;
            } else {
                const parentNode = flatten(currentTree).find(f => f.id === currentP);
                siblings = parentNode?.children || [];
            }
            const currentIdx = siblings.findIndex(s => s.id === (createChild ? '' : id));
            posInput.max = String(siblings.length + (currentIdx < 0 ? 1 : 0));
            posInput.value = String(currentIdx >= 0 ? currentIdx + 1 : (createChild ? siblings.length + 1 : 1));
        }
        parentSelect.addEventListener('change', updatePosRange);
        updatePosRange();
        posLabel.appendChild(posInput); view.body.appendChild(posLabel);
        const selectedRooms = new Set();
        if (createChild) {
            let items = window.__thkToolkit.getRoomDirectory?.() || window.__thkToolkit.getAllRooms().map(room => ({...room,key:'room:' + room.id,available:true}));
            const controls = node('div', 'thk-folder-directory-controls');
            const filter = node('select', 'thk-input-field'); filter.setAttribute('aria-label', text('rooms'));
            for (const key of ['all','group','direct','mychat']) { const option = node('option', '', text(key)); option.value = key; filter.appendChild(option); }
            filter.value = 'all'; controls.appendChild(filter);
            const reload = node('button', 'thk-chip-btn', text('reload')); reload.type = 'button'; controls.appendChild(reload);
            view.body.appendChild(controls);
            const search = node('input', 'thk-input-field'); search.placeholder = text('search');
            search.setAttribute('aria-label', text('search')); view.body.appendChild(search);
            const summary = node('p', 'thk-folder-directory-summary'); summary.setAttribute('role', 'status'); view.body.appendChild(summary);
            const selection = node('div', 'thk-folder-directory-selection');
            const selectAll = node('button', 'thk-chip-btn', text('selectAll')), clear = node('button', 'thk-chip-btn', text('clear'));
            selectAll.type = clear.type = 'button'; selection.append(selectAll, clear); view.body.appendChild(selection);
            const roomBox = node('div', 'thk-native-folder-room-choices'); view.body.appendChild(roomBox);
            const normalize = name => String(name).normalize('NFD').replace(/[\u0300-\u036f]/g, '').replace(/[đĐ]/g, 'd').toLowerCase();
            const filtered = () => items.filter(room => (filter.value === 'all' || room.type === filter.value) && normalize(room.name).includes(normalize(search.value)));
            let refreshing = false, warning = '';
            const updateSummary = () => {
                summary.textContent = (refreshing ? text('loading') + ' ' : warning ? text('cached') + ' ' : '')
                    + filtered().length + '/' + items.length + ' ' + text('items') + ' · ' + selectedRooms.size + ' ' + text('selected');
            };
            const renderRooms = () => {
                roomBox.replaceChildren();
                const visible = filtered();
                if (!visible.length) roomBox.appendChild(node('p', 'thk-leave-hint', text('empty')));
                visible.forEach(room => {
                    const label = node('label', 'thk-folder-room-choice');
                    label.setAttribute('data-room-key', room.key || 'room:' + room.id);
                    const check = node('input'); check.type = 'checkbox'; check.checked = selectedRooms.has(room.id); check.disabled = room.available === false;
                    check.setAttribute('aria-label', room.name);
                    check.addEventListener('change', () => { if (check.checked) selectedRooms.add(room.id); else selectedRooms.delete(room.id); updateSummary(); });
                    const detail = node('span', 'thk-folder-room-detail');
                    detail.append(node('span', 'thk-folder-room-name', room.name), node('span', 'thk-folder-room-kind', room.available === false ? text('pending') : text(room.type || 'group')));
                    label.append(check, detail); roomBox.appendChild(label);
                });
                updateSummary();
            };
            const refresh = async force => {
                if (!window.__thkToolkit.loadRoomDirectory) return;
                refreshing = true; reload.disabled = true; updateSummary();
                try {
                    const result = await window.__thkToolkit.loadRoomDirectory(force);
                    if (!view.backdrop.isConnected) return;
                    if (owner !== storageKey()) { view.close(); return; }
                    items = result.items; warning = result.error;
                } catch (error) { warning = error?.message || text('failed'); }
                finally { refreshing = false; reload.disabled = false; if (view.backdrop.isConnected) renderRooms(); }
            };
            selectAll.addEventListener('click', () => { filtered().filter(room => room.available !== false && room.id).forEach(room => selectedRooms.add(room.id)); renderRooms(); });
            clear.addEventListener('click', () => { selectedRooms.clear(); renderRooms(); });
            filter.addEventListener('change', renderRooms); search.addEventListener('input', renderRooms);
            reload.addEventListener('click', () => refresh(true)); renderRooms(); refresh(false);
        }
        view.body.appendChild(node('p', 'thk-leave-hint', text('local')));
        const status = node('p', 'thk-settings-status'); status.setAttribute('role', 'status'); view.body.appendChild(status);
        const save = node('button', 'thk-btn-primary', text('save')); save.type = 'button';
        save.addEventListener('click', async () => {
            if (owner !== storageKey()) { status.textContent = text('stale'); return; }
            const parent = parentSelect.value;
            if (name && !name.value.trim()) { name.focus(); return; }
            if (parent && !categories().some(category => category.id === parent)) { status.textContent = text('stale'); return; }
            save.disabled = true;
            try {
                // Check local persistence before making a server-side change.
                writeParents(readParents());
                if (createChild) createdId = await saveCategory(name.value.trim(), [...selectedRooms], createdId);
                reparent(createChild ? createdId : id, parent);
                const targetId = createChild ? createdId : id;
                const targetPos = parseInt(posInput.value, 10);
                if (!isNaN(targetPos) && targetPos >= 1) {
                    const order = readFolderOrder();
                    const currentTree = buildTree(categories(), readParents(), order);
                    let siblings = [];
                    if (!parent) {
                        siblings = currentTree.map(f => f.id);
                    } else {
                        const parentNode = flatten(currentTree).find(f => f.id === parent);
                        siblings = (parentNode?.children || []).map(f => f.id);
                    }
                    siblings = siblings.filter(sId => sId !== targetId);
                    siblings.splice(Math.max(0, targetPos - 1), 0, targetId);
                    order[parent] = siblings;
                    writeFolderOrder(order);
                }
                mount(); reveal(parent); view.close();
            } catch (error) { status.textContent = error?.message || text('failed'); }
            finally { save.disabled = false; }
        });
        view.footer.prepend(save); (name || parentSelect).focus();
    }
    function openReorderModal() {
        const list = categories();
        if (!list.length) return;
        const parents = readParents();
        let currentOrder = readFolderOrder();
        const owner = storageKey();

        const initialTree = buildTree(list, parents, currentOrder);
        const orderState = {};
        function syncOrderFromTree(treeNodes, parentId = '') {
            orderState[parentId] = treeNodes.map(n => n.id);
            for (const n of treeNodes) {
                if (n.children && n.children.length) {
                    syncOrderFromTree(n.children, n.id);
                }
            }
        }
        syncOrderFromTree(initialTree, '');

        const view = window.__thkToolkit?.panel(text('reorder'));
        if (!view) return;

        view.body.appendChild(node('p', 'thk-leave-hint', text('reorderHint')));

        const treeContainer = node('div', 'thk-reorder-tree-list');
        view.body.appendChild(treeContainer);

        const parentNameMap = new Map(list.map(c => [c.id, c.name]));

        function renderList() {
            treeContainer.replaceChildren();
            const currentTree = buildTree(list, parents, orderState);

            function renderNodes(nodes, depth = 0, parentId = '') {
                const total = nodes.length;
                nodes.forEach((folder, index) => {
                    const row = node('div', 'thk-reorder-row');
                    row.setAttribute('data-folder-id', folder.id);
                    row.style.paddingLeft = (12 + depth * 24) + 'px';

                    const info = node('div', 'thk-reorder-info');
                    if (depth > 0) {
                        const branch = node('span', 'thk-reorder-branch', '↳ ');
                        info.appendChild(branch);
                    }
                    const icon = node('span', 'thk-reorder-icon', '📁');
                    info.appendChild(icon);

                    const name = node('strong', 'thk-reorder-name', folder.name);
                    info.appendChild(name);

                    if (depth > 0 && parentId) {
                        const parentBadge = node('span', 'thk-reorder-badge', '↳ ' + (parentNameMap.get(parentId) || text('parent')));
                        info.appendChild(parentBadge);
                    } else {
                        const rootBadge = node('span', 'thk-reorder-badge thk-reorder-badge-root', text('rootBadge'));
                        info.appendChild(rootBadge);
                    }

                    const count = node('span', 'thk-reorder-count', `(${folder.rooms.length} ${text('roomsCount')})`);
                    info.appendChild(count);

                    row.appendChild(info);

                    const controls = node('div', 'thk-reorder-controls');

                    const posWrap = node('label', 'thk-reorder-pos-wrap');
                    posWrap.appendChild(node('span', 'thk-reorder-pos-label', text('pos') + ': '));
                    const posInput = node('input', 'thk-reorder-pos-input');
                    posInput.type = 'number';
                    posInput.min = '1';
                    posInput.max = String(total);
                    posInput.value = String(index + 1);
                    posInput.setAttribute('aria-label', `${folder.name} ${text('pos')}`);
                    posInput.addEventListener('change', () => {
                        let target = parseInt(posInput.value, 10);
                        if (isNaN(target)) { posInput.value = String(index + 1); return; }
                        target = Math.max(1, Math.min(total, target));
                        if (target === index + 1) return;
                        const siblings = orderState[parentId] ? [...orderState[parentId]] : nodes.map(n => n.id);
                        siblings.splice(index, 1);
                        siblings.splice(target - 1, 0, folder.id);
                        orderState[parentId] = siblings;
                        renderList();
                    });
                    posWrap.appendChild(posInput);
                    controls.appendChild(posWrap);

                    const btnUp = node('button', 'thk-chip-btn thk-reorder-btn', text('up'));
                    btnUp.type = 'button';
                    btnUp.disabled = index === 0;
                    btnUp.addEventListener('click', () => {
                        if (index === 0) return;
                        const siblings = orderState[parentId] ? [...orderState[parentId]] : nodes.map(n => n.id);
                        const temp = siblings[index - 1];
                        siblings[index - 1] = siblings[index];
                        siblings[index] = temp;
                        orderState[parentId] = siblings;
                        renderList();
                    });
                    controls.appendChild(btnUp);

                    const btnDown = node('button', 'thk-chip-btn thk-reorder-btn', text('down'));
                    btnDown.type = 'button';
                    btnDown.disabled = index === total - 1;
                    btnDown.addEventListener('click', () => {
                        if (index >= total - 1) return;
                        const siblings = orderState[parentId] ? [...orderState[parentId]] : nodes.map(n => n.id);
                        const temp = siblings[index + 1];
                        siblings[index + 1] = siblings[index];
                        siblings[index] = temp;
                        orderState[parentId] = siblings;
                        renderList();
                    });
                    controls.appendChild(btnDown);

                    row.appendChild(controls);
                    treeContainer.appendChild(row);

                    if (folder.children && folder.children.length) {
                        renderNodes(folder.children, depth + 1, folder.id);
                    }
                });
            }

            renderNodes(currentTree, 0, '');
        }

        renderList();

        const status = node('p', 'thk-settings-status');
        status.setAttribute('role', 'status');
        view.body.appendChild(status);

        const saveBtn = node('button', 'thk-btn-primary', text('saveOrder'));
        saveBtn.type = 'button';
        saveBtn.addEventListener('click', () => {
            if (storageKey() !== owner) { status.textContent = text('stale'); return; }
            writeFolderOrder(orderState);
            mount();
            view.close();
        });

        const resetBtn = node('button', 'thk-chip-btn', text('resetOrder'));
        resetBtn.type = 'button';
        resetBtn.addEventListener('click', () => {
            if (storageKey() !== owner) { status.textContent = text('stale'); return; }
            writeFolderOrder({});
            mount();
            view.close();
        });

        view.footer.prepend(resetBtn);
        view.footer.prepend(saveBtn);
    }
    function headerCategoryId(header, list) {
        const explicit = header.getAttribute('data-category-id');
        if (explicit && list.some(category => category.id === explicit)) return explicit;
        // Read the native component's category identity without changing React state.
        let fiber = header[Object.keys(header).find(key => key.startsWith('__reactFiber$'))];
        for (let depth = 0; fiber && depth < 8; depth++, fiber = fiber.return) {
            const id = fiber.memoizedProps?.category?.id;
            if (id !== undefined && list.some(category => category.id === String(id))) return String(id);
        }
        const labels = [...header.querySelectorAll('div, span')].filter(element => !element.closest('.thk-native-folder-tools'));
        return list.find(category => labels.some(label => label.textContent.trim() === category.name))?.id || '';
    }
    // Put every child branch before its parent's room list. Chatwork orders the room rows.
    function folderLayout(tree) {
        const result = [];
        let order = 0;
        function visit(folder, depth, ancestors) {
            const entry = {...folder, depth, ancestors, headerOrder:order++, descendantRooms:new Set()};
            result.push(entry);
            for (const child of folder.children) {
                const nested = visit(child, depth + 1, [...ancestors, folder.id]);
                child.rooms.forEach(id => entry.descendantRooms.add(id));
                nested.descendantRooms.forEach(id => entry.descendantRooms.add(id));
            }
            entry.roomsOrder = order++;
            return entry;
        }
        tree.forEach(folder => visit(folder, 0, []));
        return result;
    }
    function roomId(row) {
        const direct = row.getAttribute('data-rid') || row.getAttribute('data-room-id');
        if (direct) return direct;
        const nativeId = (row.id || row.getAttribute('id') || '').match(/^(?:_?room(?:ListItem)?[-_]?)?(\d+)$/i);
        if (nativeId) return nativeId[1];
        const marked = row.querySelector('[data-rid], [data-room-id]');
        const explicit = marked?.getAttribute('data-rid') || marked?.getAttribute('data-room-id');
        if (explicit) return explicit;
        const link = row.matches('a[href]') ? row : row.querySelector('a[href*="rid"]');
        const match = link?.getAttribute('href')?.match(/(?:#!rid|[?&]rid=)(\d+)/);
        if (match) return match[1];
        let fiber = row[Object.keys(row).find(key => key.startsWith('__reactFiber$'))];
        for (let depth = 0; fiber && depth < 8; depth++, fiber = fiber.return) {
            const props = fiber.memoizedProps;
            const id = value(props?.room?.identity ?? props?.room?.id ?? props?.roomId ?? props?.rid);
            if (id !== undefined && id !== null) return String(id);
        }
        return '';
    }
    function layoutRoomRows(state, roomOrder, hiddenIds) {
        const rows = new Set(state.rooms.children);
        for (const [row, originalOrder] of state.rows) if (!rows.has(row)) {
            row.removeAttribute('data-thk-folder-room-hidden');
            if (row.style.order !== originalOrder) row.style.order = originalOrder;
            state.rows.delete(row);
        }
        // Preserve Chatwork's system sort order (natural DOM order)
        [...rows].forEach((row, index) => {
            const id = roomId(row);
            if (!state.rows.has(row)) state.rows.set(row, row.style.order || '');
            folderOrder(row, index);
            folderAttr(row, 'data-thk-folder-room-hidden', hiddenIds.has(id));
        });
    }
    function isUnclassifiedHeading(element) {
        const label = (element?.textContent || '').normalize('NFD').replace(/[\u0300-\u036f]/g, '').replace(/[đĐ]/g, 'd');
        return /chua.*phan loai|uncategori[sz]ed|unclassified|未分類/i.test(label);
    }
    function mountRootRooms(host, list, layout) {
        const categorized = new Set(list.flatMap(folder => folder.rooms));
        const categoryLists = new Set([...managed.values()].map(state => state.rooms));
        const active = new Set(), headings = new Set();
        const rootOrder = layout.length * 2;
        for (const rooms of host?.querySelectorAll('ul') || []) {
            if (categoryLists.has(rooms) || rooms.parentElement?.closest('ul')
                || rooms.previousElementSibling?.matches('[role="button"][aria-expanded]')
                || ![...rooms.children].some(row => roomId(row)) && !isUnclassifiedHeading(rooms.previousElementSibling)) continue;
            active.add(rooms);
            let state = rootLists.get(rooms);
            if (!state) {
                state = {rooms, roomsOrder:rooms.style.order || '', rows:new Map()}; rootLists.set(rooms, state);
            }
            folderClass(rooms, 'thk-native-root-rooms'); folderOrder(rooms, rootOrder + active.size + 1);
            layoutRoomRows(state, [...rooms.children].map(roomId), categorized);
            // The native unclassified heading/separator share the folder flex flow.
            for (let heading = rooms.previousElementSibling; heading; heading = heading.previousElementSibling) {
                if (!isUnclassifiedHeading(heading) && heading.getAttribute('role') !== 'separator') break;
                headings.add(heading);
                if (!rootHeadings.has(heading)) rootHeadings.set(heading, heading.style.order || '');
                folderOrder(heading, rootOrder);
            }
        }
        for (const [rooms, state] of rootLists) if (!active.has(rooms)) {
            clearRooms(state); rootLists.delete(rooms);
        }
        for (const [heading, originalOrder] of rootHeadings) if (!headings.has(heading)) {
            heading.style.order = originalOrder; rootHeadings.delete(heading);
        }
    }
    function mountFolderFlow(headers) {
        let container = headers.values().next().value?.parentElement || null;
        for (const header of headers) {
            while (container && !container.contains(header)) container = container.parentElement;
        }
        if (folderContainer !== container) {
            folderContainer?.classList.remove('thk-native-folder-list');
            folderContainer = container;
        }
        if (container) folderClass(container, 'thk-native-folder-list');

        // CSS order only compares flex siblings. Flatten native wrappers visually
        // so headers and room lists can interleave without moving React nodes.
        const wrappers = new Set();
        for (const header of headers) {
            for (let wrapper = header.parentElement; wrapper && wrapper !== container && !wrappers.has(wrapper); wrapper = wrapper.parentElement) {
                wrappers.add(wrapper);
            }
        }
        for (const wrapper of folderWrappers) if (!wrappers.has(wrapper)) {
            wrapper.classList.remove('thk-native-folder-wrapper'); folderWrappers.delete(wrapper);
        }
        for (const wrapper of wrappers) {
            folderClass(wrapper, 'thk-native-folder-wrapper'); folderWrappers.add(wrapper);
        }
    }
    function mountSharedRoomScroll(host, layout) {
        const scrollHosts = new Set(), flow = new Set(), dividers = new Set(), ordered = new Set();
        const roots = [...rootLists.keys()];
        let common = folderContainer;
        while (common && !roots.every(rooms => common.contains(rooms))) common = common.parentElement;
        if (host && folderContainer && roots.length && common && host.contains(common)) {
            scrollHosts.add(common);
            const areas = [{element:folderContainer, order:0}, ...roots.map((rooms,index) => ({element:rooms, order:layout.length * 2 + index + 1}))];
            for (const {element, order} of areas) {
                if (element === common) continue;
                if (element === folderContainer) flow.add(element);
                let branch = element;
                for (let parent = element.parentElement; parent && parent !== common; parent = parent.parentElement) {
                    flow.add(parent); branch = parent;
                }
                if (branch !== element) {
                    ordered.add(branch);
                    if (!sharedBranchOrder.has(branch)) sharedBranchOrder.set(branch, branch.style.order || '');
                    folderOrder(branch, order);
                }
            }
            common.querySelectorAll('[role="separator"]').forEach(divider => dividers.add(divider));
        }
        for (const [current, next, className] of [[sharedScrollHosts,scrollHosts,'thk-native-unified-room-scroll'],[sharedFlow,flow,'thk-native-room-flow'],[sharedDividers,dividers,'thk-native-room-divider']]) {
            for (const element of current) if (!next.has(element)) { element.classList.remove(className); current.delete(element); }
            for (const element of next) if (!current.has(element)) { element.classList.add(className); current.add(element); }
        }
        for (const [branch, originalOrder] of sharedBranchOrder) if (!ordered.has(branch)) {
            branch.style.order = originalOrder; sharedBranchOrder.delete(branch);
        }
    }
    function clearRooms(state) {
        for (const [row, order] of state.rows) {
            row.removeAttribute('data-thk-folder-room-hidden'); row.style.order = order;
        }
        state.rows.clear();
        if (state.rooms) {
            state.rooms.classList.remove('thk-native-root-rooms');
            state.rooms.classList.remove('thk-native-folder-rooms'); state.rooms.removeAttribute('data-thk-folder-hidden');
            state.rooms.style.removeProperty('--thk-folder-depth'); state.rooms.style.order = state.roomsOrder;
        }
    }
    function clearState(header, state) {
        state.tools.remove(); header.classList.remove('thk-native-folder-heading');
        header.removeAttribute('data-thk-native-folder-id'); header.removeAttribute('data-thk-folder-hidden');
        header.style.removeProperty('--thk-folder-depth'); header.style.order = state.order;
        clearRooms(state);
    }
    let categoryMenu = null;
    function closeCategoryMenu() {
        for (const state of managed.values()) state.tools.remove();
        categoryMenu = null;
    }
    function mountCategoryMenu() {
        if (!categoryMenu) return;
        const {trigger, header, owner} = categoryMenu;
        const state = managed.get(header);
        if (!trigger.isConnected || !state || owner !== storageKey()) { closeCategoryMenu(); return; }
        const controlled = document.getElementById(trigger.getAttribute('aria-controls') || '');
        const visible = element => element && element.getClientRects().length && !element.closest('[hidden], [aria-hidden="true"]');
        const menu = visible(controlled) ? controlled : [...document.querySelectorAll('[role="menu"]')].find(element => visible(element));
        if (!menu) { state.tools.remove(); return; }
        if (state.tools.parentElement !== menu) menu.appendChild(state.tools);
    }
    document.addEventListener('click', event => {
        if (event.target.closest?.('.thk-native-folder-tools')) return;
        const trigger = event.target.closest?.('button, [role="button"]');
        const header = trigger?.closest('[data-thk-native-folder-id]');
        const label = (trigger?.getAttribute('aria-label') || '') + ' ' + (trigger?.getAttribute('title') || '');
        if (header && trigger !== header && (/menu|メニュー/i.test(label) || /^(menu|true)$/.test(trigger.getAttribute('aria-haspopup') || ''))) {
            closeCategoryMenu();
            categoryMenu = {trigger, header, owner:storageKey()};
        } else if (!event.target.closest?.('[role="menu"]')) {
            closeCategoryMenu();
        }
        // Immediate UI synchronization when expanding or collapsing folders
        if (trigger && (trigger === header || trigger.getAttribute?.('aria-expanded') !== null || trigger.matches?.('.thk-native-folder-heading'))) {
            if (typeof window.requestAnimationFrame === 'function') {
                window.requestAnimationFrame(() => mount());
            } else if (typeof setTimeout === 'function') {
                setTimeout(() => mount(), 0);
            } else {
                mount();
            }
        }
    }, true);
    document.addEventListener('keydown', event => { if (event.key === 'Escape') closeCategoryMenu(); }, true);
    function mount() {
        // Remove the former standalone widget, including its layout overrides.
        document.getElementById('thk-room-tree-panel')?.remove(); document.getElementById('thk-room-tree-actions')?.remove();
        for (const className of ['thk-room-tree-host', 'thk-room-list-content', 'thk-room-list-controls', 'thk-room-list-control-slot', 'thk-room-sidebar-host']) {
            document.querySelectorAll('.' + className).forEach(element => element.classList.remove(className));
        }
        const host = document.querySelector('#_roomListArea.roomListWithSwitch, #roomListWithSwitch, .roomListWithSwitch, [class*="roomListWithSwitch"]');
        trackScrollHost(host);
        const list = categories(), layout = folderLayout(buildTree(list, readParents(), readFolderOrder()));
        const native = new Map();
        host?.querySelectorAll('[role="button"][aria-expanded]').forEach(header => {
            if (header.parentElement?.closest('[role="button"][aria-expanded]')) return;
            const id = headerCategoryId(header, list); if (id) native.set(id, header);
        });
        const active = new Set();
        for (const folder of layout) {
            const header = native.get(folder.id); if (!header) continue;
            active.add(header);
            let state = managed.get(header);
            if (state && state.id !== folder.id) { clearState(header, state); managed.delete(header); state = null; }
            if (!state) {
                const tools = node('div', 'thk-native-folder-tools'); tools.setAttribute('role', 'group');
                tools.addEventListener('mousedown', event => { event.preventDefault(); event.stopPropagation(); });
                for (const mode of ['child', 'parent']) {
                    const control = node('button', 'thk-native-folder-option'); control.type = 'button';
                    control.setAttribute('role', 'menuitem'); control.setAttribute('data-thk-folder-action', mode);
                    control.addEventListener('click', event => {
                        event.preventDefault(); event.stopPropagation();
                        const trigger = categoryMenu?.trigger;
                        trigger?.click(); closeCategoryMenu();
                        openEditor(folder.id, mode === 'child');
                    });
                    tools.appendChild(control);
                }
                state = {id:folder.id, tools, order:header.style.order || '', rooms:null, roomsOrder:'', rows:new Map()}; managed.set(header, state);
            }
            [...state.tools.children].forEach((control, position) => {
                const label = text(position === 0 ? 'child' : 'parent');
                const content = position === 0 ? label : '↳ ' + label;
                if (control.textContent !== content) control.textContent = content;
                if (control.getAttribute('aria-label') !== label) control.setAttribute('aria-label', label);
                control.disabled = position === 0 && (!services().api?.add || !services().filters?.refreshCategory);
            });
            const hidden = folder.ancestors.some(id => native.get(id)?.getAttribute('aria-expanded') === 'false');
            folderClass(header, 'thk-native-folder-heading'); folderAttr(header, 'data-thk-native-folder-id', folder.id);
            folderAttr(header, 'data-thk-folder-hidden', hidden); folderStyle(header, '--thk-folder-depth', folder.depth);
            folderOrder(header, folder.headerOrder);
            const rooms = header.nextElementSibling?.tagName === 'UL' ? header.nextElementSibling : null;
            if (rootLists.has(rooms)) { clearRooms(rootLists.get(rooms)); rootLists.delete(rooms); }
            if (state.rooms !== rooms) {
                clearRooms(state); state.rooms = rooms; state.roomsOrder = rooms?.style.order || '';
            }
            if (rooms) {
                folderClass(rooms, 'thk-native-folder-rooms'); folderAttr(rooms, 'data-thk-folder-hidden', hidden || header.getAttribute('aria-expanded') === 'false');
                folderStyle(rooms, '--thk-folder-depth', folder.depth); folderOrder(rooms, folder.roomsOrder);
                layoutRoomRows(state, folder.rooms, folder.descendantRooms);
            }
        }
        for (const [header, state] of managed) if (!active.has(header)) { clearState(header, state); managed.delete(header); }
        mountFolderFlow(active);
        const merge = isMergeEnabled();
        mountRootRooms(merge ? host : null, list, layout);
        mountSharedRoomScroll(merge ? host : null, layout);
        mountCategoryMenu();
    }
    window.__thkRoomFolders = {mount, scheduleMount, isScrolling, isMergeEnabled, setMergeEnabled, getTree, openEditor, openReorderModal, readFolderOrder, writeFolderOrder, reparent, saveCategory, buildTree, exportTree, previewImport, importTree};
    if (document.readyState === 'loading') document.addEventListener('DOMContentLoaded', mount); else mount();
})();
