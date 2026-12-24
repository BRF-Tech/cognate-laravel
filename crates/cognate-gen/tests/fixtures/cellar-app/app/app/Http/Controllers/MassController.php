<?php

namespace App\Http\Controllers;

use App\Models\Cask;
use App\Models\Crew;
use App\Models\Keg;
use App\Models\Open;
use App\Models\Tub;
use Illuminate\Http\JsonResponse;
use Illuminate\Http\Request;
use Illuminate\Support\Facades\DB;

class MassController extends Controller
{
    public function createRow(Request $request): JsonResponse
    {
        $data = $request->validate(['name' => 'required|string', 'kind' => 'nullable|string', 'qty' => 'sometimes|integer', 'ok' => 'boolean']);
        $row = Keg::create($data);

        return response()->json($row, 201);
    }

    public function quietRow(Request $request): JsonResponse
    {
        $data = $request->validate(['name' => 'required|string', 'kind' => 'nullable|string', 'qty' => 'sometimes|integer', 'ok' => 'boolean']);
        Keg::create($data);

        return response()->json(['done' => true], 201);
    }

    public function quietidRow(Request $request): JsonResponse
    {
        $data = $request->validate(['name' => 'required|string', 'kind' => 'nullable|string', 'qty' => 'sometimes|integer', 'ok' => 'boolean']);
        $row = Keg::create($data);

        return response()->json(['id' => $row->id, 'name' => $row->name], 201);
    }

    public function quietupdateRow(Request $request): JsonResponse
    {
        $data = $request->validate(['name' => 'required|string', 'kind' => 'nullable|string', 'qty' => 'sometimes|integer', 'ok' => 'boolean']);
        $row = Keg::findOrFail(1);
        $row->update($data);

        return response()->json(['done' => true]);
    }

    public function directRow(Request $request): JsonResponse
    {
        $data = $request->validate(['name' => 'required|string', 'kind' => 'nullable|string', 'qty' => 'sometimes|integer', 'ok' => 'boolean']);
        return response()->json(['data' => Keg::create($data)], 201);
    }

    public function returnedRow(Request $request): Keg
    {
        $data = $request->validate(['name' => 'required|string', 'kind' => 'nullable|string', 'qty' => 'sometimes|integer', 'ok' => 'boolean']);
        return Keg::create($data);
    }

    public function inlineRow(Request $request): JsonResponse
    {
        $row = Keg::create($request->validate(['name' => 'required|string', 'kind' => 'nullable|string', 'qty' => 'sometimes|integer']));

        return response()->json($row, 201);
    }

    public function inlinejsonRow(Request $request): JsonResponse
    {
        return response()->json(Keg::create($request->validate(['name' => 'required|string', 'kind' => 'nullable|string'])), 201);
    }

    public function neededRow(Request $request): JsonResponse
    {
        $data = $request->validate(['name' => 'required|string', 'qty' => 'required|integer', 'ok' => 'required|boolean']);
        $row = Keg::create($data);

        return response()->json($row, 201);
    }

    public function plainrulesRow(Request $request): JsonResponse
    {
        $data = $request->validate(['name' => 'required', 'kind' => 'max:20', 'due' => 'nullable|date']);
        $row = Keg::create($data);

        return response()->json($row, 201);
    }

    public function mergeRow(Request $request): JsonResponse
    {
        $data = $request->validate(['name' => 'required|string', 'kind' => 'nullable|string', 'qty' => 'sometimes|integer', 'ok' => 'boolean']);
        $row = Keg::create(array_merge($data, ['state' => 'm', 'kind' => 'merged']));

        return response()->json($row, 201);
    }

    public function mergefillRow(Request $request): JsonResponse
    {
        $data = $request->validate(['name' => 'required|string', 'kind' => 'nullable|string', 'qty' => 'sometimes|integer', 'ok' => 'boolean']);
        $row = Keg::create(array_merge($data, ['kind' => 'merged', 'pin' => '12']));

        return response()->json($row, 201);
    }

    public function mergeunderRow(Request $request): JsonResponse
    {
        $data = $request->validate(['name' => 'required|string', 'kind' => 'nullable|string', 'qty' => 'sometimes|integer', 'ok' => 'boolean']);
        $row = Keg::create(array_merge(['kind' => 'under', 'pin' => '1'], $data));

        return response()->json($row, 201);
    }

    public function spreadRow(Request $request): JsonResponse
    {
        $data = $request->validate(['name' => 'required|string', 'kind' => 'nullable|string', 'qty' => 'sometimes|integer', 'ok' => 'boolean']);
        $row = Keg::create([...$data, 'kind' => 'spread']);

        return response()->json($row, 201);
    }

    public function plusRow(Request $request): JsonResponse
    {
        $data = $request->validate(['name' => 'required|string', 'kind' => 'nullable|string', 'qty' => 'sometimes|integer', 'ok' => 'boolean']);
        $row = Keg::create($data + ['pin' => '7', 'name' => 'never']);

        return response()->json($row, 201);
    }

    public function setRow(Request $request): JsonResponse
    {
        $data = $request->validate(['name' => 'required|string', 'kind' => 'nullable|string', 'qty' => 'sometimes|integer', 'ok' => 'boolean']);
        $data['kind'] = strtoupper($data['name']);
        $data['state'] = 'set';
        $row = Keg::create($data);

        return response()->json($row, 201);
    }

    public function setreadRow(Request $request): JsonResponse
    {
        $data = $request->validate(['name' => 'required|string', 'kind' => 'nullable|string', 'qty' => 'sometimes|integer', 'ok' => 'boolean']);
        $data['kind'] = $data['kind'] ?? 'other';
        $row = Keg::create($data);

        return response()->json(['row' => $row, 'kind' => $data['kind']], 201);
    }

    public function setifRow(Request $request): JsonResponse
    {
        $data = $request->validate(['name' => 'required|string', 'kind' => 'nullable|string', 'qty' => 'sometimes|integer', 'ok' => 'boolean']);
        if ($request->boolean('ok')) {
            $data['kind'] = 'branch';
        }
        $row = Keg::create($data);

        return response()->json($row, 201);
    }

    public function unsetRow(Request $request): JsonResponse
    {
        $data = $request->validate(['name' => 'required|string', 'kind' => 'nullable|string', 'qty' => 'sometimes|integer', 'ok' => 'boolean']);
        unset($data['qty']);
        $row = Keg::create($data);

        return response()->json($row, 201);
    }

    public function renamedRow(Request $request): JsonResponse
    {
        $data = $request->validate(['name' => 'required|string', 'kind' => 'nullable|string', 'qty' => 'sometimes|integer', 'ok' => 'boolean']);
        $attributes = array_merge($data, ['kind' => 'renamed']);
        $row = Keg::create($attributes);

        return response()->json($row, 201);
    }

    public function literalRow(Request $request): JsonResponse
    {
        $data = $request->validate(['name' => 'required|string', 'kind' => 'nullable|string', 'qty' => 'sometimes|integer', 'ok' => 'boolean']);
        $attributes = ['name' => $data['name'], 'qty' => $data['qty'] ?? 1];
        $row = Keg::create($attributes);

        return response()->json($row, 201);
    }

    public function relatedRow(Request $request): JsonResponse
    {
        $data = $request->validate(['name' => 'required|string', 'kind' => 'nullable|string', 'qty' => 'sometimes|integer', 'ok' => 'boolean']);
        $crew = Crew::findOrFail(1);
        $row = $crew->kegs()->create($data);

        return response()->json($row, 201);
    }

    public function relatedsetRow(Request $request): JsonResponse
    {
        $data = $request->validate(['name' => 'required|string', 'kind' => 'nullable|string', 'qty' => 'sometimes|integer', 'ok' => 'boolean']);
        $crew = Crew::findOrFail(1);
        $data['crew_id'] = 9;
        $row = $crew->kegs()->create($data);

        return response()->json($row, 201);
    }

    public function updateRow(Request $request): JsonResponse
    {
        $data = $request->validate(['name' => 'required|string', 'kind' => 'nullable|string', 'qty' => 'sometimes|integer', 'ok' => 'boolean']);
        $row = Keg::findOrFail(1);
        $row->update($data);

        return response()->json($row);
    }

    public function updatemergeRow(Request $request): JsonResponse
    {
        $data = $request->validate(['name' => 'required|string', 'kind' => 'nullable|string', 'qty' => 'sometimes|integer', 'ok' => 'boolean']);
        $row = Keg::findOrFail(1);
        $row->update(array_merge($data, ['pin' => '5', 'state' => 'u']));

        return response()->json($row);
    }

    public function updateplainRow(Request $request): JsonResponse
    {
        $row = Keg::findOrFail(1);
        $row->update(['kind' => 'dry', 'qty' => 1]);

        return response()->json($row);
    }

    public function updateinlineRow(Request $request): JsonResponse
    {
        $row = Keg::findOrFail(1);
        $row->update($request->validate(['name' => 'sometimes|required|string', 'kind' => 'nullable|string', 'qty' => 'sometimes|integer']));

        return response()->json($row);
    }

    public function updateopenRow(Request $request): JsonResponse
    {
        $row = Keg::findOrFail(1);
        $data = $request->validate(['name' => 'sometimes|required|string', 'kind' => 'nullable|string', 'ok' => 'boolean']);
        $row->update($data);

        return response()->json($row->fresh());
    }

    public function fillsaveRow(Request $request): JsonResponse
    {
        $data = $request->validate(['name' => 'required|string', 'kind' => 'nullable|string', 'qty' => 'sometimes|integer', 'ok' => 'boolean']);
        $row = Keg::findOrFail(1);
        $row->fill($data)->save();

        return response()->json($row);
    }

    public function fillthenRow(Request $request): JsonResponse
    {
        $data = $request->validate(['name' => 'required|string', 'kind' => 'nullable|string', 'qty' => 'sometimes|integer', 'ok' => 'boolean']);
        $row = Keg::findOrFail(1);
        $row->fill($data);
        $row->save();

        return response()->json($row);
    }

    public function newsaveRow(Request $request): JsonResponse
    {
        $data = $request->validate(['name' => 'required|string', 'kind' => 'nullable|string', 'qty' => 'sometimes|integer', 'ok' => 'boolean']);
        $row = new Keg($data);
        $row->save();

        return response()->json($row, 201);
    }

    public function newsetRow(Request $request): JsonResponse
    {
        $data = $request->validate(['name' => 'required|string', 'kind' => 'nullable|string', 'qty' => 'sometimes|integer', 'ok' => 'boolean']);
        $row = new Keg($data);
        $row->crew_id = 1;
        $row->state = 'mine';
        $row->save();

        return response()->json($row, 201);
    }

    public function newfillRow(Request $request): JsonResponse
    {
        $data = $request->validate(['name' => 'required|string', 'kind' => 'nullable|string', 'qty' => 'sometimes|integer', 'ok' => 'boolean']);
        $row = new Keg;
        $row->fill($data);
        $row->save();

        return response()->json($row, 201);
    }

    public function newreturnedRow(Request $request): Keg
    {
        $data = $request->validate(['name' => 'required|string', 'kind' => 'nullable|string', 'qty' => 'sometimes|integer', 'ok' => 'boolean']);
        $row = new Keg($data);
        $row->save();

        return $row;
    }

    public function transactionRow(Request $request): JsonResponse
    {
        $data = $request->validate(['name' => 'required|string', 'kind' => 'nullable|string', 'qty' => 'sometimes|integer', 'ok' => 'boolean']);
        $row = DB::transaction(function () use ($data) {
            return Keg::create($data);
        });

        return response()->json($row, 201);
    }

    public function guardedRow(Request $request): JsonResponse
    {
        $data = $request->validate(['name' => 'required|string', 'kind' => 'nullable|string', 'qty' => 'sometimes|integer', 'ok' => 'boolean']);
        $row = Open::create($data);

        return response()->json($row, 201);
    }

    public function twiceRow(Request $request): JsonResponse
    {
        $data = $request->validate(['name' => 'required|string', 'kind' => 'nullable|string', 'qty' => 'sometimes|integer', 'ok' => 'boolean']);
        $row = Keg::create($data);
        $row->update($data);

        return response()->json($row, 201);
    }

    public function stateRow(Request $request): JsonResponse
    {
        $data = $request->validate(['name' => 'required|string', 'kind' => 'nullable|string', 'qty' => 'sometimes|integer', 'ok' => 'boolean']);
        $row = Keg::create($data);

        return response()->json(['id' => $row->id, 'qty' => $row->qty, 'state' => $row->state], 201);
    }

    public function kindreadRow(Request $request): JsonResponse
    {
        $data = $request->validate(['name' => 'required|string', 'kind' => 'nullable|string', 'qty' => 'sometimes|integer', 'ok' => 'boolean']);
        $row = Keg::create($data);

        return response()->json(['name' => $row->name, 'kind' => $row->kind], 201);
    }

    public function firstorRow(Request $request): JsonResponse
    {
        $data = $request->validate(['name' => 'required|string', 'kind' => 'nullable|string', 'qty' => 'sometimes|integer', 'ok' => 'boolean']);
        $row = Keg::firstOrCreate(['name' => $data['name']], $data);

        return response()->json($row);
    }

    public function upsertRow(Request $request): JsonResponse
    {
        $data = $request->validate(['name' => 'required|string', 'kind' => 'nullable|string', 'qty' => 'sometimes|integer', 'ok' => 'boolean']);
        $row = Keg::updateOrCreate(['name' => $data['name']], $data);

        return response()->json($row);
    }

    public function onlyRow(Request $request): JsonResponse
    {
        $row = Keg::create($request->only(['name', 'kind']));

        return response()->json($row, 201);
    }

    public function allRow(Request $request): JsonResponse
    {
        $row = Keg::create($request->all());

        return response()->json($row, 201);
    }

    public function helperRow(Request $request): JsonResponse
    {
        $data = $request->validate(['name' => 'required|string', 'kind' => 'nullable|string', 'qty' => 'sometimes|integer', 'ok' => 'boolean']);
        $row = $this->store($data);

        return response()->json($row, 201);
    }

    public function wholeRow(Request $request): JsonResponse
    {
        $data = $request->validate(['name' => 'required|string', 'kind' => 'nullable|string', 'qty' => 'sometimes|integer', 'ok' => 'boolean']);
        $row = Keg::create($data);

        return response()->json(['data' => $data, 'name' => $row->name], 201);
    }

    public function setelseRow(Request $request): JsonResponse
    {
        $data = $request->validate(['name' => 'required|string', 'kind' => 'nullable|string', 'qty' => 'sometimes|integer', 'ok' => 'boolean']);
        if ($request->boolean('ok')) {
            $data['kind'] = 'yes';
        } else {
            $data['kind'] = $data['name'].'-no';
        }
        $row = Keg::create($data);

        return response()->json($row, 201);
    }

    public function setnewRow(Request $request): JsonResponse
    {
        $data = $request->validate(['name' => 'required|string', 'kind' => 'nullable|string', 'qty' => 'sometimes|integer', 'ok' => 'boolean']);
        if ($request->boolean('ok')) {
            $pin = 'p-'.$data['name'];
            $data['pin'] = $pin;
            $data['due'] = '2031-02-03 04:05:06';
        }
        $row = Keg::create($data);

        return response()->json($row, 201);
    }

    public function unsetifRow(Request $request): JsonResponse
    {
        $data = $request->validate(['name' => 'required|string', 'kind' => 'nullable|string', 'qty' => 'sometimes|integer', 'ok' => 'boolean']);
        if (($data['qty'] ?? 0) > 5) {
            unset($data['qty']);
        }
        $row = Keg::create($data);

        return response()->json($row, 201);
    }

    public function updatesetRow(Request $request): JsonResponse
    {
        $data = $request->validate(['name' => 'required|string', 'kind' => 'nullable|string', 'qty' => 'sometimes|integer', 'ok' => 'boolean']);
        $row = Keg::findOrFail(1);
        if ($request->boolean('ok')) {
            $data['kind'] = 'set';
        }
        $row->update($data);

        return response()->json($row);
    }

    public function updateunsetRow(Request $request): JsonResponse
    {
        $data = $request->validate(['name' => 'required|string', 'kind' => 'nullable|string', 'qty' => 'sometimes|integer', 'ok' => 'boolean']);
        $row = Keg::findOrFail(1);
        if (empty($data['kind'])) {
            unset($data['kind']);
        }
        $row->update($data);

        return response()->json($row);
    }

    public function plusunderRow(Request $request): JsonResponse
    {
        $data = $request->validate(['name' => 'required|string', 'kind' => 'nullable|string', 'qty' => 'sometimes|integer', 'ok' => 'boolean']);
        $row = Keg::create($data + ['kind' => 'under', 'pin' => '1']);

        return response()->json($row, 201);
    }

    public function txinsideRow(Request $request): JsonResponse
    {
        $row = DB::transaction(function () use ($request) {
            $data = $request->validate(['name' => 'required|string', 'kind' => 'nullable|string']);

            return Keg::create($data);
        });

        return response()->json($row, 201);
    }

    public function txreturnedRow(Request $request): Keg
    {
        $data = $request->validate(['name' => 'required|string', 'kind' => 'nullable|string', 'qty' => 'sometimes|integer', 'ok' => 'boolean']);
        return DB::transaction(fn () => Keg::create($data));
    }

    public function upsertallRow(Request $request): JsonResponse
    {
        $data = $request->validate(['name' => 'required|string', 'qty' => 'required|integer']);
        $row = Keg::updateOrCreate(['name' => $data['name']], $data);

        return response()->json($row);
    }

    public function firstorallRow(Request $request): JsonResponse
    {
        $data = $request->validate(['name' => 'required|string', 'qty' => 'required|integer']);
        $row = Keg::firstOrCreate(['name' => $data['name']], $data);

        return response()->json($row);
    }

    public function goneRow(Request $request): JsonResponse
    {
        $row = Keg::findOrFail(1);
        $row->delete();

        return response()->json(['done' => true]);
    }

    public function goneemptyRow(Request $request): JsonResponse
    {
        $row = Keg::findOrFail(1);
        $row->delete();

        return response()->json(null, 204);
    }

    public function goneshownRow(Request $request): JsonResponse
    {
        $row = Keg::findOrFail(1);
        $row->delete();

        return response()->json($row);
    }

    public function gonechainRow(Request $request): JsonResponse
    {
        Keg::findOrFail(1)->delete();

        return response()->json(['done' => true]);
    }

    public function gonefirstRow(Request $request): JsonResponse
    {
        Keg::where('name', 'old')->firstOrFail()->delete();

        return response()->json(['done' => true]);
    }

    public function gonemissingRow(Request $request): JsonResponse
    {
        Keg::findOrFail(77)->delete();

        return response()->json(['done' => true]);
    }

    public function goneifRow(Request $request): JsonResponse
    {
        $row = Keg::findOrFail(1);
        if ($row->qty === 1) {
            $row->delete();
        }

        return response()->json(['name' => $row->name]);
    }

    public function goneforceRow(Request $request): JsonResponse
    {
        $row = Keg::findOrFail(1);
        $row->forceDelete();

        return response()->json(['done' => true]);
    }

    public function gonetxRow(Request $request): JsonResponse
    {
        $row = Keg::findOrFail(1);
        DB::transaction(function () use ($row) {
            $row->delete();
            Keg::create(['name' => 'after']);
        });

        return response()->json(['done' => true]);
    }

    public function goneeachRow(Request $request): JsonResponse
    {
        foreach (Keg::where('name', 'old')->get() as $row) {
            $row->delete();
        }

        return response()->json(['left' => Keg::count()]);
    }

    public function destroyedRow(Request $request): JsonResponse
    {
        Keg::destroy(1);

        return response()->json(['done' => true]);
    }

    public function destroyedmanyRow(Request $request): JsonResponse
    {
        Keg::destroy([1, 2]);

        return response()->json(['done' => true]);
    }

    public function queriedRow(Request $request): JsonResponse
    {
        Keg::where('name', 'old')->delete();

        return response()->json(['done' => true]);
    }

    public function countedRow(Request $request): JsonResponse
    {
        $count = Keg::where('name', 'old')->delete();

        return response()->json(['count' => $count]);
    }

    public function crewgoneRow(Request $request): JsonResponse
    {
        $crew = Crew::findOrFail(1);
        $crew->kegs()->delete();

        return response()->json(['done' => true]);
    }

    public function nocontentRow(Request $request): \Illuminate\Http\Response
    {
        $row = Keg::findOrFail(1);
        $row->delete();

        return response()->noContent();
    }

    public function observedRow(Request $request): JsonResponse
    {
        $row = Tub::findOrFail(1);
        $row->delete();

        return response()->json(['done' => true]);
    }

    public function softshownRow(Cask $cask): JsonResponse
    {
        return response()->json($cask);
    }

    public function softgoneRow(Cask $cask): JsonResponse
    {
        $cask->delete();

        return response()->json(['done' => true]);
    }

    public function softgoneshownRow(Cask $cask): JsonResponse
    {
        $cask->delete();

        return response()->json($cask);
    }

    public function softforcedRow(Request $request): JsonResponse
    {
        $cask = Cask::withTrashed()->findOrFail(2);
        $cask->forceDelete();

        return response()->json(['done' => true]);
    }

    public function softbackRow(Request $request): JsonResponse
    {
        $cask = Cask::onlyTrashed()->findOrFail(2);
        $cask->restore();

        return response()->json($cask);
    }

    public function softbackmissRow(Request $request): JsonResponse
    {
        $cask = Cask::onlyTrashed()->findOrFail(1);
        $cask->restore();

        return response()->json($cask);
    }

    public function softbackanyRow(Request $request): JsonResponse
    {
        $cask = Cask::withTrashed()->findOrFail(1);
        $cask->restore();

        return response()->json($cask);
    }

    public function softfindRow(Request $request): JsonResponse
    {
        return response()->json(['a' => Cask::find(1), 'b' => Cask::find(2)]);
    }

    public function softallRow(Request $request): JsonResponse
    {
        return response()->json(Cask::all());
    }

    public function softlistRow(Request $request): JsonResponse
    {
        return response()->json(Cask::orderBy('name')->get());
    }

    public function softtrashRow(Request $request): JsonResponse
    {
        return response()->json(Cask::onlyTrashed()->latest('deleted_at')->get());
    }

    public function softbothRow(Request $request): JsonResponse
    {
        return response()->json(Cask::withTrashed()->orderBy('id')->get());
    }

    public function softwhereRow(Request $request): JsonResponse
    {
        return response()->json(['a' => Cask::where('name', 'c2')->first(), 'n' => Cask::where('name', 'c2')->exists()]);
    }

    public function softcountRow(Request $request): JsonResponse
    {
        return response()->json(['count' => Cask::count()]);
    }

    public function softgroupRow(Request $request): JsonResponse
    {
        return response()->json(Cask::where(fn ($q) => $q->where('name', 'c1')->orWhere('name', 'c2'))->get());
    }

    public function softqueryRow(Request $request): JsonResponse
    {
        Cask::where('crew_id', 1)->delete();

        return response()->json(['done' => true]);
    }

    public function softquerybkRow(Request $request): JsonResponse
    {
        Cask::where('crew_id', 1)->restore();

        return response()->json(['done' => true]);
    }

    public function softqueryfcRow(Request $request): JsonResponse
    {
        Cask::where('crew_id', 1)->forceDelete();

        return response()->json(['done' => true]);
    }

    public function softupdateRow(Request $request): JsonResponse
    {
        Cask::where('crew_id', 1)->update(['name' => 'x']);

        return response()->json(['done' => true]);
    }

    public function softsaveRow(Cask $cask): JsonResponse
    {
        $cask->name = 'y';
        $cask->save();

        return response()->json($cask);
    }

    public function softmadeRow(Request $request): JsonResponse
    {
        return response()->json(Cask::create(['name' => 'c4']), 201);
    }

    public function softrelRow(Request $request): JsonResponse
    {
        $crew = Crew::findOrFail(1);

        return response()->json($crew->casks);
    }

    public function softrelqRow(Request $request): JsonResponse
    {
        $crew = Crew::findOrFail(1);

        return response()->json(['n' => $crew->casks()->count(), 'all' => $crew->casks()->withTrashed()->count()]);
    }

    public function softwithRow(Request $request): JsonResponse
    {
        return response()->json(Crew::with('casks')->get());
    }

    public function softloadRow(Request $request): JsonResponse
    {
        $crew = Crew::findOrFail(1);

        return response()->json($crew->load('casks'));
    }

    public function softparentRow(Request $request): JsonResponse
    {
        $row = Keg::findOrFail(1);

        return response()->json(['cask' => $row->cask]);
    }

    public function softparentwRow(Request $request): JsonResponse
    {
        return response()->json(Keg::with('cask')->get());
    }

    public function softfirstRow(Request $request): JsonResponse
    {
        $cask = Cask::firstOrCreate(['name' => 'c2']);

        return response()->json(['id' => $cask->id]);
    }

    public function softtrashedRow(Request $request): JsonResponse
    {
        $cask = Cask::withTrashed()->findOrFail(2);

        return response()->json(['t' => $cask->trashed()]);
    }

    public function softfreshRow(Cask $cask): JsonResponse
    {
        $cask->delete();

        return response()->json(['at' => $cask->fresh()->name]);
    }

    public function softuniqueRow(Request $request): JsonResponse
    {
        $request->merge(['name' => 'c2']);
        $request->validate(['name' => 'unique:casks,name']);

        return response()->json(['done' => true]);
    }

    public function dirtyoneRow(Request $request): JsonResponse
    {
        $data = $request->validate(['name' => 'required|string', 'kind' => 'nullable|string', 'qty' => 'sometimes|integer', 'ok' => 'boolean']);
        $row = Keg::findOrFail(1);
        $row->fill($data);
        if ($row->isDirty('name')) {
            $row->state = 'moved';
        }
        $row->save();

        return response()->json($row);
    }

    public function dirtytwoRow(Request $request): JsonResponse
    {
        $data = $request->validate(['name' => 'required|string', 'kind' => 'nullable|string', 'qty' => 'sometimes|integer', 'ok' => 'boolean']);
        $row = Keg::findOrFail(1);
        $row->fill($data);
        if ($row->isDirty('name')) {
            $row->state = 'moved';
        }
        if ($row->isDirty('qty')) {
            $row->crew_id = 9;
            $row->due = null;
        }
        $row->save();

        return response()->json($row->fresh());
    }

    public function updateoptionsRow(Request $request): JsonResponse
    {
        $data = $request->validate(['name' => 'required|string', 'kind' => 'nullable|string', 'qty' => 'sometimes|integer', 'ok' => 'boolean']);
        $row = Keg::findOrFail(1);
        $row->update($data, ['timestamps' => false]);

        return response()->json($row);
    }

    private function store(array $data): Keg
    {
        return Keg::create($data);
    }
}
