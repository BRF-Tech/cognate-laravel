<?php

namespace App\Http\Controllers;

use App\Jobs\AskPartner;
use App\Jobs\CallPartner;
use App\Jobs\MarkLater;
use App\Jobs\MarkParcel;
use App\Jobs\NotifyPartner;
use App\Jobs\PollPartner;
use App\Jobs\RejectParcel;
use App\Jobs\RelayParcel;
use App\Jobs\SealParcel;
use App\Jobs\WeighParcel;
use App\Models\Parcel;
use App\Models\Partner;
use App\Services\Sorter;
use Illuminate\Http\JsonResponse;
use Illuminate\Support\Facades\DB;

class ParcelController
{
    public function __construct(private readonly Sorter $sorter) {}

    /** A job between two writes: it sees the first one only. */
    public function send(Parcel $parcel): JsonResponse
    {
        $parcel->update(['status' => 'packed']);
        MarkParcel::dispatch($parcel->id, 'sent', 'fragile');
        $parcel->update(['status' => 'sent']);

        return response()->json(['status' => $parcel->status]);
    }

    /** On a queue of its own. */
    public function route(Parcel $parcel): JsonResponse
    {
        $parcel->update(['status' => 'routed']);
        MarkParcel::dispatch($parcel->id)->onQueue('slow');

        return response()->json(['status' => $parcel->status]);
    }

    /** Inside a transaction, through a service. */
    public function sort(Parcel $parcel): JsonResponse
    {
        $sorted = $this->sorter->sort($parcel);

        return response()->json(['status' => $sorted->status]);
    }

    /** The transaction rolls back, and so does what the job wrote. */
    public function drop(Parcel $parcel): JsonResponse
    {
        DB::transaction(function () use ($parcel) {
            $parcel->update(['status' => 'dropped']);
            MarkParcel::dispatch($parcel->id, 'dropped');
            abort(410, 'The parcel is gone.');
        });

        return response()->json(['status' => $parcel->status]);
    }

    /** After the commit, in the order they were sent. */
    public function later(Parcel $parcel): JsonResponse
    {
        DB::transaction(function () use ($parcel) {
            $parcel->update(['status' => 'first']);
            MarkLater::dispatch($parcel->id, 'one');
            MarkParcel::dispatch($parcel->id, 'two')->afterCommit();
            $parcel->update(['status' => 'last']);
        });

        return response()->json(['status' => $parcel->status]);
    }

    /** An inner transaction's jobs wait for the outer one. */
    public function nested(Parcel $parcel): JsonResponse
    {
        DB::transaction(function () use ($parcel) {
            DB::transaction(function () use ($parcel) {
                $parcel->update(['status' => 'inner']);
                MarkLater::dispatch($parcel->id, 'inner');
            });
            $parcel->update(['status' => 'outer']);
        });

        return response()->json(['status' => $parcel->status]);
    }

    /** Rolled back: the job never runs. */
    public function undo(Parcel $parcel): JsonResponse
    {
        DB::transaction(function () use ($parcel) {
            $parcel->update(['status' => 'undone']);
            MarkLater::dispatch($parcel->id, 'undone');
            abort(410, 'The parcel is gone.');
        });

        return response()->json(['status' => $parcel->status]);
    }

    /** The first job fails after the commit: the rows stay, and the second job doesn't run. */
    public function stop(Parcel $parcel): JsonResponse
    {
        DB::transaction(function () use ($parcel) {
            $parcel->update(['status' => 'stopped']);
            MarkLater::dispatch($parcel->id, 'stop');
            MarkLater::dispatch($parcel->id, 'after');
        });

        return response()->json(['status' => $parcel->status]);
    }

    /** The job reads the row: a change that isn't saved stays here, and what it writes there. */
    public function weigh(Parcel $parcel, int $grams): JsonResponse
    {
        $parcel->status = 'unsaved';
        WeighParcel::dispatch($parcel, $grams);

        return response()->json(['status' => $parcel->status, 'grams' => $parcel->grams]);
    }

    /** The job's row is gone when it runs. */
    public function lost(Parcel $parcel): JsonResponse
    {
        $parcel->delete();
        WeighParcel::dispatch($parcel, 5);

        return response()->json(['status' => $parcel->status]);
    }

    public function reject(Parcel $parcel, string $kind): JsonResponse
    {
        $parcel->update(['status' => 'rejected']);
        RejectParcel::dispatch($parcel->id, $kind);

        return response()->json(['status' => $parcel->status]);
    }

    public function relay(Parcel $parcel): JsonResponse
    {
        RelayParcel::dispatch($parcel->id);

        return response()->json(['status' => $parcel->status]);
    }

    public function notify(Parcel $parcel, Partner $partner): JsonResponse
    {
        $parcel->update(['status' => 'told']);
        NotifyPartner::dispatch($partner->id, $parcel->id, 'told');

        return response()->json(['status' => $parcel->status]);
    }

    public function ask(Parcel $parcel, Partner $partner): JsonResponse
    {
        AskPartner::dispatch($partner->id, $parcel->id);

        return response()->json(['status' => $parcel->status]);
    }

    public function call(Parcel $parcel, Partner $partner): JsonResponse
    {
        $parcel->update(['status' => 'called']);
        CallPartner::dispatch($partner->id, $parcel->id);

        return response()->json(['status' => $parcel->status]);
    }

    /** Without the parcel, which the job may do without. */
    public function poll(Parcel $parcel, Partner $partner): JsonResponse
    {
        $parcel->update(['status' => 'polled']);
        PollPartner::dispatch($partner->id);

        return response()->json(['status' => $parcel->status]);
    }

    /** The job isn't translated: 501, and nothing is written. */
    public function seal(Parcel $parcel): JsonResponse
    {
        $parcel->update(['status' => 'sealed']);
        SealParcel::dispatch($parcel->id);

        return response()->json(['status' => $parcel->status]);
    }
}
