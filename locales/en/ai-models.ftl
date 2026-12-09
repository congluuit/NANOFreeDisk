# DevCache → AI models (docs/AI_LEFTOVERS.md §7). Every key must exist in
# vi/ai-models.ftl too.

dev-tab-models = AI models
mdl-intro = Models downloaded for local AI, one row per model: Hugging Face, Ollama, LM Studio, GPT4All, Whisper, PyTorch, and large model files in Downloads, Desktop and Documents. Nothing is ticked until you tick it.
mdl-rescan = Scan again
mdl-rescan-hint = Looks for models again (read-only: nothing is deleted).
mdl-unused = Not used for 3 months
mdl-unused-hint = Shows only models whose files have not changed in 90 days.
mdl-loading = Looking for downloaded models… (read-only)
mdl-summary = { $count ->
        [one] 1 model
       *[other] { $count } models
    }, { $size } in total. The Hugging Face, Ollama and LM Studio rows on the Caches tab hold the same files; here they are split per model.
mdl-error = The models could not be listed: { $message }
mdl-retry = Try again
mdl-none = No downloaded models were found.
mdl-none-searched = Folders searched:
mdl-none-filtered = Every model was used in the last 3 months.
mdl-show-all = Show all models
mdl-group-hugging-face = Hugging Face
mdl-group-ollama = Ollama
mdl-group-lm-studio = LM Studio
mdl-group-other = Other models and files
mdl-source-gpt4all = GPT4All
mdl-source-whisper = Whisper
mdl-source-torch = PyTorch
mdl-source-file = Model file
mdl-kind-dataset = dataset
mdl-kind-space = Space
mdl-running = { $apps } is running. Close it to remove its models; NANOFreeDisk never closes it for you.
mdl-used-today = Last used today
mdl-used-days = Last used { $n ->
        [one] 1 day ago
       *[other] { $n } days ago
    }
mdl-used-months = Last used { $n } months ago
mdl-used-years = Last used { $n ->
        [one] 1 year ago
       *[other] { $n } years ago
    }
mdl-used-unknown = Last use unknown
mdl-used-hint = Estimated from the newest file times of the model. Apps do not record when they load a model.
mdl-shared = Shares layers with { $count ->
        [one] 1 other model
       *[other] { $count } other models
    }: { $size } stays when this one goes.
mdl-remove-n = Remove { $count ->
        [one] 1 model
       *[other] { $count } models
    } ({ $size })
mdl-remove-hint = Asks first. Models go to the quarantine and can be restored from Cleanup history for 7 days.
mdl-confirm-title = Remove these models?
mdl-confirm-body = { $count ->
        [one] This model ({ $size }) goes to the quarantine. You can restore it from Cleanup history for 7 days, then it is deleted.
       *[other] These { $count } models ({ $size }) go to the quarantine. You can restore them from Cleanup history for 7 days, then they are deleted.
    } If an app needs a model later, it downloads it again.
mdl-confirm-shared = { $size } of Ollama layers stay because other models use them.
mdl-confirm-refused = { $count ->
        [one] 1 picked model can no longer be removed and is left out.
       *[other] { $count } picked models can no longer be removed and are left out.
    }
mdl-confirm-running = Close { $apps } first. Models of a running app are not removed.
mdl-confirm-go = Remove models
mdl-close-first = Close { $apps } first, then remove the models again.
activity-kind-ai-models = AI models removed
reason-model-shared = Another model still uses this layer, so it stays.
