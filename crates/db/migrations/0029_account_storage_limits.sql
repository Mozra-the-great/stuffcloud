-- The other limits of single accounts (#50, ADR 0061). Applied once by the migration runner; never edit an
-- applied migration, add a new file instead.

-- As `sites`: a column without a value follows the settings group `quotas`.
ALTER TABLE account_limits ADD COLUMN storage_megabytes INTEGER CHECK (storage_megabytes >= 0);
ALTER TABLE account_limits ADD COLUMN site_megabytes INTEGER CHECK (site_megabytes >= 1);
ALTER TABLE account_limits ADD COLUMN site_files INTEGER CHECK (site_files >= 1);
ALTER TABLE account_limits ADD COLUMN site_folders INTEGER CHECK (site_folders >= 1);
