<?php

namespace App\Models;

/** In the tenant's schema (model:show reported no attributes): it extends the app's `TitledRecord`, which declares an accessor and a mutator on `title`, so its cast set isn't provable. */
class Ingot extends TitledRecord
{
}
