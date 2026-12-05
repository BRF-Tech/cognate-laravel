<?php

if (! function_exists('fixture_money')) {
    function fixture_money(int|float $amount, $currency = 'TRY'): string
    {
        return number_format($amount, 2).' '.$currency;
    }
}
