-- M7-R4 resumable search index builds: persist DRV-02 page_token cursor per building generation.
ALTER TABLE search_index_generations ADD COLUMN resume_page_cursor TEXT;
