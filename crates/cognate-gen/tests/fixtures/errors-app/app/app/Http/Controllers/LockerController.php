<?php

namespace App\Http\Controllers;

use App\Models\Card;
use App\Models\Locker;

/**
 * Each cast whose write Eloquent transforms for security, read and written one way per method:
 * read (a bound model, a found one through `?->`, `pluck()`), serialized, written (`create()`,
 * an attribute and `save()`, `update()`, `updateOrCreate()`, a query's `update()`). `label` has
 * no cast: the same methods on it show each way is translated for a plain column.
 */
class LockerController
{
    public function readLabel(Locker $locker)
    {
        return ['v' => $locker->label];
    }

    public function findLabel(int $id)
    {
        return ['v' => Locker::find($id)?->label];
    }

    public function pluckLabel()
    {
        return Locker::query()->pluck('label');
    }

    public function createLabel()
    {
        $locker = Locker::create(['label' => 'a label']);

        return ['id' => $locker->id];
    }

    public function saveLabel(Locker $locker)
    {
        $locker->label = 'a label';
        $locker->save();

        return ['id' => $locker->id];
    }

    public function updateLabel(Locker $locker)
    {
        $locker->update(['label' => 'a label']);

        return ['id' => $locker->id];
    }

    public function upsertLabel()
    {
        $locker = Locker::updateOrCreate(['label' => 'made'], ['label' => 'a label']);

        return ['id' => $locker->id];
    }

    public function queryUpdateLabel(int $id)
    {
        $n = Locker::query()->where('id', $id)->update(['label' => 'a label']);

        return ['n' => $n];
    }

    public function readSecret(Locker $locker)
    {
        return ['v' => $locker->secret];
    }

    public function findSecret(int $id)
    {
        return ['v' => Locker::find($id)?->secret];
    }

    public function pluckSecret()
    {
        return Locker::query()->pluck('secret');
    }

    public function createSecret()
    {
        $locker = Locker::create(['label' => 'made', 'secret' => 'a secret']);

        return ['id' => $locker->id];
    }

    public function saveSecret(Locker $locker)
    {
        $locker->secret = 'a secret';
        $locker->save();

        return ['id' => $locker->id];
    }

    public function updateSecret(Locker $locker)
    {
        $locker->update(['secret' => 'a secret']);

        return ['id' => $locker->id];
    }

    public function upsertSecret()
    {
        $locker = Locker::updateOrCreate(['label' => 'made'], ['secret' => 'a secret']);

        return ['id' => $locker->id];
    }

    public function queryUpdateSecret(int $id)
    {
        $n = Locker::query()->where('id', $id)->update(['secret' => 'a secret']);

        return ['n' => $n];
    }

    public function readTags(Locker $locker)
    {
        return ['v' => $locker->tags];
    }

    public function findTags(int $id)
    {
        return ['v' => Locker::find($id)?->tags];
    }

    public function pluckTags()
    {
        return Locker::query()->pluck('tags');
    }

    public function createTags()
    {
        $locker = Locker::create(['label' => 'made', 'tags' => ['a' => 1]]);

        return ['id' => $locker->id];
    }

    public function saveTags(Locker $locker)
    {
        $locker->tags = ['a' => 1];
        $locker->save();

        return ['id' => $locker->id];
    }

    public function updateTags(Locker $locker)
    {
        $locker->update(['tags' => ['a' => 1]]);

        return ['id' => $locker->id];
    }

    public function upsertTags()
    {
        $locker = Locker::updateOrCreate(['label' => 'made'], ['tags' => ['a' => 1]]);

        return ['id' => $locker->id];
    }

    public function queryUpdateTags(int $id)
    {
        $n = Locker::query()->where('id', $id)->update(['tags' => ['a' => 1]]);

        return ['n' => $n];
    }

    public function readJnote(Locker $locker)
    {
        return ['v' => $locker->jnote];
    }

    public function findJnote(int $id)
    {
        return ['v' => Locker::find($id)?->jnote];
    }

    public function pluckJnote()
    {
        return Locker::query()->pluck('jnote');
    }

    public function createJnote()
    {
        $locker = Locker::create(['label' => 'made', 'jnote' => ['a' => 1]]);

        return ['id' => $locker->id];
    }

    public function saveJnote(Locker $locker)
    {
        $locker->jnote = ['a' => 1];
        $locker->save();

        return ['id' => $locker->id];
    }

    public function updateJnote(Locker $locker)
    {
        $locker->update(['jnote' => ['a' => 1]]);

        return ['id' => $locker->id];
    }

    public function upsertJnote()
    {
        $locker = Locker::updateOrCreate(['label' => 'made'], ['jnote' => ['a' => 1]]);

        return ['id' => $locker->id];
    }

    public function queryUpdateJnote(int $id)
    {
        $n = Locker::query()->where('id', $id)->update(['jnote' => ['a' => 1]]);

        return ['n' => $n];
    }

    public function readItems(Locker $locker)
    {
        return ['v' => $locker->items];
    }

    public function findItems(int $id)
    {
        return ['v' => Locker::find($id)?->items];
    }

    public function pluckItems()
    {
        return Locker::query()->pluck('items');
    }

    public function createItems()
    {
        $locker = Locker::create(['label' => 'made', 'items' => ['a' => 1]]);

        return ['id' => $locker->id];
    }

    public function saveItems(Locker $locker)
    {
        $locker->items = ['a' => 1];
        $locker->save();

        return ['id' => $locker->id];
    }

    public function updateItems(Locker $locker)
    {
        $locker->update(['items' => ['a' => 1]]);

        return ['id' => $locker->id];
    }

    public function upsertItems()
    {
        $locker = Locker::updateOrCreate(['label' => 'made'], ['items' => ['a' => 1]]);

        return ['id' => $locker->id];
    }

    public function queryUpdateItems(int $id)
    {
        $n = Locker::query()->where('id', $id)->update(['items' => ['a' => 1]]);

        return ['n' => $n];
    }

    public function readShape(Locker $locker)
    {
        return ['v' => $locker->shape];
    }

    public function findShape(int $id)
    {
        return ['v' => Locker::find($id)?->shape];
    }

    public function pluckShape()
    {
        return Locker::query()->pluck('shape');
    }

    public function createShape()
    {
        $locker = Locker::create(['label' => 'made', 'shape' => ['a' => 1]]);

        return ['id' => $locker->id];
    }

    public function saveShape(Locker $locker)
    {
        $locker->shape = ['a' => 1];
        $locker->save();

        return ['id' => $locker->id];
    }

    public function updateShape(Locker $locker)
    {
        $locker->update(['shape' => ['a' => 1]]);

        return ['id' => $locker->id];
    }

    public function upsertShape()
    {
        $locker = Locker::updateOrCreate(['label' => 'made'], ['shape' => ['a' => 1]]);

        return ['id' => $locker->id];
    }

    public function queryUpdateShape(int $id)
    {
        $n = Locker::query()->where('id', $id)->update(['shape' => ['a' => 1]]);

        return ['n' => $n];
    }

    public function readVault(Locker $locker)
    {
        return ['v' => $locker->vault];
    }

    public function findVault(int $id)
    {
        return ['v' => Locker::find($id)?->vault];
    }

    public function pluckVault()
    {
        return Locker::query()->pluck('vault');
    }

    public function createVault()
    {
        $locker = Locker::create(['label' => 'made', 'vault' => ['a' => 1]]);

        return ['id' => $locker->id];
    }

    public function saveVault(Locker $locker)
    {
        $locker->vault = ['a' => 1];
        $locker->save();

        return ['id' => $locker->id];
    }

    public function updateVault(Locker $locker)
    {
        $locker->update(['vault' => ['a' => 1]]);

        return ['id' => $locker->id];
    }

    public function upsertVault()
    {
        $locker = Locker::updateOrCreate(['label' => 'made'], ['vault' => ['a' => 1]]);

        return ['id' => $locker->id];
    }

    public function queryUpdateVault(int $id)
    {
        $n = Locker::query()->where('id', $id)->update(['vault' => ['a' => 1]]);

        return ['n' => $n];
    }

    public function readBag(Locker $locker)
    {
        return ['v' => $locker->bag];
    }

    public function findBag(int $id)
    {
        return ['v' => Locker::find($id)?->bag];
    }

    public function pluckBag()
    {
        return Locker::query()->pluck('bag');
    }

    public function createBag()
    {
        $locker = Locker::create(['label' => 'made', 'bag' => ['a' => 1]]);

        return ['id' => $locker->id];
    }

    public function saveBag(Locker $locker)
    {
        $locker->bag = ['a' => 1];
        $locker->save();

        return ['id' => $locker->id];
    }

    public function updateBag(Locker $locker)
    {
        $locker->update(['bag' => ['a' => 1]]);

        return ['id' => $locker->id];
    }

    public function upsertBag()
    {
        $locker = Locker::updateOrCreate(['label' => 'made'], ['bag' => ['a' => 1]]);

        return ['id' => $locker->id];
    }

    public function queryUpdateBag(int $id)
    {
        $n = Locker::query()->where('id', $id)->update(['bag' => ['a' => 1]]);

        return ['n' => $n];
    }

    public function readPin(Locker $locker)
    {
        return ['v' => $locker->pin];
    }

    public function findPin(int $id)
    {
        return ['v' => Locker::find($id)?->pin];
    }

    public function pluckPin()
    {
        return Locker::query()->pluck('pin');
    }

    public function createPin()
    {
        $locker = Locker::create(['label' => 'made', 'pin' => 'a pin']);

        return ['id' => $locker->id];
    }

    public function savePin(Locker $locker)
    {
        $locker->pin = 'a pin';
        $locker->save();

        return ['id' => $locker->id];
    }

    public function updatePin(Locker $locker)
    {
        $locker->update(['pin' => 'a pin']);

        return ['id' => $locker->id];
    }

    public function upsertPin()
    {
        $locker = Locker::updateOrCreate(['label' => 'made'], ['pin' => 'a pin']);

        return ['id' => $locker->id];
    }

    public function queryUpdatePin(int $id)
    {
        $n = Locker::query()->where('id', $id)->update(['pin' => 'a pin']);

        return ['n' => $n];
    }

    public function createTagsText()
    {
        $locker = Locker::create(['label' => 'made', 'tags' => 'a secret']);

        return ['id' => $locker->id];
    }

    public function createJnoteText()
    {
        $locker = Locker::create(['label' => 'made', 'jnote' => 'a secret']);

        return ['id' => $locker->id];
    }

    public function createItemsText()
    {
        $locker = Locker::create(['label' => 'made', 'items' => 'a secret']);

        return ['id' => $locker->id];
    }

    public function createShapeText()
    {
        $locker = Locker::create(['label' => 'made', 'shape' => 'a secret']);

        return ['id' => $locker->id];
    }

    public function createVaultText()
    {
        $locker = Locker::create(['label' => 'made', 'vault' => 'a secret']);

        return ['id' => $locker->id];
    }

    public function createBagText()
    {
        $locker = Locker::create(['label' => 'made', 'bag' => 'a secret']);

        return ['id' => $locker->id];
    }

    public function show(Locker $locker)
    {
        return $locker;
    }

    public function showArray(Locker $locker)
    {
        return $locker->toArray();
    }

    public function showCard(Card $card)
    {
        return $card;
    }
}
