<?php

namespace App\Http\Controllers;

use App\Models\Formatset;
use App\Models\Logicset;
use App\Models\Mergeset;
use App\Models\Stampset;
use App\Models\Traitset;

/**
 * Time columns of models model:show reported no attributes for: the model's own literal
 * `datetime` cast is a date cast only when nothing else can change it.
 */
class StampsetController
{
    public function aRead(Stampset $stampset)
    {
        return ['at' => $stampset->astamp];
    }

    public function aWrite()
    {
        Stampset::create(['astamp' => now()]);

        return ['made' => true];
    }

    public function bWrite()
    {
        Stampset::create(['bstamp' => now()]);

        return ['made' => true];
    }

    public function formatRead(Formatset $formatset)
    {
        return ['at' => $formatset->fstamp];
    }

    public function traitRead(Traitset $traitset)
    {
        return ['at' => $traitset->tstamp];
    }

    public function mergeRead(Mergeset $mergeset)
    {
        return ['at' => $mergeset->mstamp];
    }

    public function logicRead(Logicset $logicset)
    {
        return ['at' => $logicset->lstamp];
    }
}
